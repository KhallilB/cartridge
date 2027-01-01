//! What each item of a C list sets once its macros are written out, which can be more than one field.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::c_scan::{Built, CSource, Token, TokenKind};
use super::c_uses::Texts;
use super::labels::{join_lines, words};
use super::macro_calls::Macros;
use super::make_flags;
use super::source::Source;
use super::symbols::Symbols;
use super::write_out::Writer;

/// What looking for a file costs, next to reading a letter.
const LOOK: usize = 10_000;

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

/// What the whole project says about a name.
pub(super) struct Names<'s> {
    pub symbols: &'s Symbols,
    /// Whether some macro puts the name together out of parts.
    pub is_made: Box<dyn Fn(&str) -> bool + 's>,
}

/// Each name that isn't a macro's, and whether every `enum` could be written out.
#[derive(Debug)]
struct Declared {
    names: BTreeSet<String>,
    whole: bool,
}

/// Every macro one C list can use: those of any header, and of each C file that includes the list.
#[derive(Debug)]
pub(super) struct Reach {
    macros: Macros,
    /// The macros that open or close a bracket without its other half.
    uneven: BTreeSet<String>,
    files: BTreeMap<String, Rc<str>>,
    /// Those files by each way an `#include` can name them.
    ends: BTreeMap<String, BTreeSet<String>>,
    /// Names that are variables or `enum` members, not macros.
    declared: OnceCell<Declared>,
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
        let mut ends = BTreeMap::<String, BTreeSet<String>>::new();
        let mut add = |ends: &mut BTreeMap<_, BTreeSet<_>>, path: &str, text: Rc<str>| {
            for end in endings(path) {
                ends.entry(end.into()).or_default().insert(path.into());
            }
            files.insert(path.to_string(), Rc::clone(&text));
            (path.to_string(), text)
        };
        let starts = texts.c.iter().filter(|(path, _)| is_start(path));
        let starts = starts.map(|(path, text)| add(&mut ends, path, Rc::clone(text)));
        let mut next: Vec<_> = starts.collect();
        let mut missing = BTreeSet::new();
        while let Some((path, text)) = next.pop() {
            let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
            for name in includes(&text).flatten() {
                if ends.contains_key(without_dots(name))
                    || !missing.insert((folder.to_string(), name.to_string()))
                {
                    continue;
                }
                source.budget.start();
                let may_look = source.budget.spend(LOOK);
                let found = may_look.then(|| read_included(source, folder, name));
                if let Some((path, text)) = found.flatten() {
                    next.push(add(&mut ends, &path, text));
                }
            }
        }
        let mut macros = Macros::with(Rc::clone(&source.budget));
        macros.add_defines("Makefile", &make_flags::defines(source));
        for (path, text) in &files {
            add_defines(&mut macros, path, text);
        }
        macros.find_opens();
        Self {
            uneven: macros.leading_to(&|found| !is_even(&found.body)),
            macros,
            files,
            ends,
            declared: OnceCell::new(),
            incomplete: !texts.all_c,
            is_included,
        }
    }

    pub fn may_miss_a_list(&self) -> bool {
        self.incomplete && !self.is_included
    }

    /// What an item sets besides its first field, if anything.
    pub fn extra(&self, names: &Names<'_>, c: &CSource<'_>, item: &[Token]) -> Option<Extra> {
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
            let found = self.fields(names, &way);
            all.fields.extend(found.fields);
            all.unclear = all.unclear.or(found.unclear);
        }
        (all != Extra::default()).then_some(all)
    }

    /// What an item with its macros written out sets, apart from its first field.
    fn fields(&self, names: &Names<'_>, text: &str) -> Extra {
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
                    let Some((name, _)) = field_name(&c, after) else {
                        return Extra::unclear(ODD);
                    };
                    found.fields.extend(self.names_of(name));
                }
                TokenKind::Mark(b'.') if n == 0 => {
                    let (name, _) = field_name(&c, &c.tokens).unwrap_or_default();
                    let names = self.names_of(name).into_iter();
                    found.fields.extend(names.filter(|new| new != name));
                }
                TokenKind::Name if braces == 0 => {
                    let is_field = before.is_some_and(|t| t.kind == TokenKind::Mark(b'.'));
                    let calls = after
                        .first()
                        .is_some_and(|t| t.kind == TokenKind::Mark(b'('));
                    let name = c.str(token);
                    if !is_field && self.is_lost(names, name, calls) {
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
    fn is_lost(&self, names: &Names<'_>, name: &str, calls: bool) -> bool {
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
            None => {
                !names.symbols.may_have(name)
                    && !self.declared().names.contains(name)
                    && !(names.is_made)(name)
            }
        }
    }

    fn why_lost(&self, name: &str) -> String {
        if self.macros.in_c(name).is_some() {
            return format!("uses {name}, which leads back to itself");
        }
        if self.incomplete {
            return format!("uses {name}, and not every file could be searched for it");
        }
        if !self.declared().whole {
            return format!("uses {name}, and an enum here couldn't be written out in full");
        }
        format!("uses {name}, and Cartridge can't find what it stands for")
    }

    fn declared(&self) -> &Declared {
        self.declared.get_or_init(|| {
            let (mut names, mut whole) = (BTreeSet::new(), true);
            for (path, text) in &self.files {
                let Ok(c) = CSource::scan(path, text) else {
                    continue;
                };
                names.extend(declared(&c).map(String::from));
                for list in enums(&c) {
                    let (ways, all) = self.members_written_out(&c, list);
                    whole &= all;
                    for way in ways {
                        let made = CSource::scan("", &way);
                        names.extend(made.iter().flat_map(|c| declared(c).map(String::from)));
                    }
                }
            }
            Declared { names, whole }
        })
    }

    /// An `enum` that gets members from macros, each way a build may write it.
    fn members_written_out(&self, c: &CSource<'_>, list: &[Token]) -> (Vec<String>, bool) {
        let mut text = String::from("enum { ");
        for token in list {
            let word = c.str(token);
            if token.kind != TokenKind::Directive {
                text.push_str(word);
                text.push(' ');
            }
            // A list macro's lines can be in a file of their own.
            for name in includes(word).flatten() {
                let paths = self.ends.get(without_dots(name)).into_iter().flatten();
                let files = paths.filter_map(|path| self.files.get_key_value(path));
                let scanned = files.filter_map(|(path, text)| CSource::scan(path, text).ok());
                for c in scanned {
                    let all = c.tokens.iter().filter(|t| t.kind != TokenKind::Directive);
                    text.extend(all.flat_map(|t| [c.str(t), " "]));
                }
            }
        }
        if !words(&text).any(|word| self.macros.opens.contains(word)) {
            return (Vec::new(), true);
        }
        text.push('}');
        self.macros.budget.start();
        let mut writer = Writer::new(&self.macros, "", false);
        (writer.in_c(&text), !writer.unclear)
    }
}

/// The name in `.name =` or `.name.part[0] =`, and the number of the `=`.
pub(super) fn field_name<'a>(c: &CSource<'a>, tokens: &[Token]) -> Option<(&'a str, usize)> {
    let equals = tokens
        .iter()
        .position(|t| t.kind == TokenKind::Mark(b'='))?;
    let (mut depth, mut before) = (0_usize, None);
    for token in tokens.get(..equals)? {
        match token.kind {
            TokenKind::Mark(b'[') if before.is_some() => depth += 1,
            TokenKind::Mark(b']') => depth = depth.checked_sub(1)?,
            _ if depth > 0 => {}
            TokenKind::Mark(b'.') if before != Some(TokenKind::Mark(b'.')) => {}
            TokenKind::Name if before == Some(TokenKind::Mark(b'.')) => {}
            _ => return None,
        }
        before = Some(token.kind);
    }
    let name = tokens.get(1).filter(|t| t.kind == TokenKind::Name)?;
    (depth == 0 && before != Some(TokenKind::Mark(b'.'))).then(|| (c.str(name), equals))
}

/// What is between the brackets of each `enum`.
fn enums<'t>(c: &'t CSource<'_>) -> impl Iterator<Item = &'t [Token]> {
    enum_lists(c).into_iter().filter_map(|open| {
        let inside = c.tokens.get(open + 1..)?;
        let ends = |t: &Token| matches!(t.kind, TokenKind::Mark(b'}' | b';' | b'{'));
        inside.get(..inside.iter().position(ends)?)
    })
}

/// The `{` of each `enum` that has its members here.
fn enum_lists(c: &CSource<'_>) -> BTreeSet<usize> {
    let (mut all, mut brackets) = (BTreeSet::new(), 0_usize);
    for (n, token) in c.tokens.iter().enumerate() {
        match token.kind {
            TokenKind::Mark(b'(') => brackets += 1,
            TokenKind::Mark(b')') => brackets = brackets.saturating_sub(1),
            TokenKind::Mark(b';' | b'{' | b'}') => brackets = 0,
            // One in brackets is what a function is given.
            TokenKind::Name if brackets == 0 && c.str(token) == "enum" => {
                all.extend(enum_list(c, n + 1));
            }
            _ => {}
        }
    }
    all
}

/// The `{` of one `enum`, past its name, its type and anything like `__attribute__((packed))`.
fn enum_list(c: &CSource<'_>, mut at: usize) -> Option<usize> {
    let mut is_named = false;
    loop {
        let token = c.tokens.get(at)?;
        match token.kind {
            TokenKind::Mark(b'{') => return Some(at),
            TokenKind::Mark(b'[' | b']' | b':') | TokenKind::Directive => at += 1,
            TokenKind::Name if c.str(token) != "enum" => {
                let Some(next) = past_brackets(c, at + 1) else {
                    is_named = true;
                    at += 1;
                    continue;
                };
                // `enum Kind pick(void) {` opens a function.
                let opens = c.tokens.get(next)?.kind == TokenKind::Mark(b'{');
                if opens && is_named && !is_attribute(c, at) {
                    return None;
                }
                at = next;
            }
            _ => return None,
        }
    }
}

/// What comes after the `( )` that starts here.
fn past_brackets(c: &CSource<'_>, from: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (n, token) in c.tokens.iter().enumerate().skip(from) {
        match token.kind {
            TokenKind::Mark(b'(') => depth += 1,
            TokenKind::Mark(b')') if depth == 1 => return Some(n + 1),
            TokenKind::Mark(b')') => depth = depth.checked_sub(1)?,
            TokenKind::Mark(b';' | b'{' | b'}') => return None,
            _ if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

fn is_attribute(c: &CSource<'_>, at: usize) -> bool {
    let word = c.tokens.get(at).map(|token| c.str(token));
    matches!(word, Some("__attribute__" | "__attribute"))
}

/// Each member of an `enum`, and each type, field, variable and function. One all in capitals
/// may be a macro, so it counts only where nothing but a declaration can be.
fn declared<'c>(c: &'c CSource<'_>) -> impl Iterator<Item = &'c str> {
    let lists = enum_lists(c);
    let (mut open, mut depth, mut brackets, mut in_value) = (false, 0_usize, 0_usize, false);
    let all = c.tokens.iter().enumerate();
    all.filter_map(move |(n, token)| {
        match token.kind {
            TokenKind::Mark(b'{') => {
                depth += 1;
                open |= lists.contains(&n);
            }
            TokenKind::Mark(b'}') => {
                depth = depth.saturating_sub(1);
                open = false;
            }
            TokenKind::Mark(b'(') => brackets += 1,
            TokenKind::Mark(b')') => brackets = brackets.saturating_sub(1),
            TokenKind::Mark(b'=') if depth == 0 => in_value = true,
            TokenKind::Mark(b',') if depth == 0 && brackets == 0 => in_value = false,
            TokenKind::Mark(b';') => (brackets, in_value) = (0, false),
            TokenKind::Name if token.built != Built::Never => {
                let name = c.str(token);
                let after = c.tokens.get(n + 1).map_or(TokenKind::Directive, |t| t.kind);
                let has_value = matches!(after, TokenKind::Mark(b'[' | b'='));
                let is_plain = name.bytes().any(|b| b.is_ascii_lowercase());
                // One in a `struct` is a field, which `sizeof` can name.
                let is_field = matches!(after, TokenKind::Mark(b';' | b'['));
                let is_variable = match is_plain {
                    true => depth == 0 || is_field,
                    false => {
                        let is_declared = !in_value && is_declared(c, n, brackets);
                        depth == 0 && (has_value || is_declared)
                    }
                };
                let ends = matches!(after, TokenKind::Mark(b',' | b'=' | b'}'))
                    || after == TokenKind::Directive
                    || is_attribute(c, n + 1);
                return (is_variable || open && ends).then_some(name);
            }
            _ => {}
        }
        None
    })
}

/// Whether the name at `n` is a variable or function after its type, outside any `{ }`.
fn is_declared(c: &CSource<'_>, n: usize, brackets: usize) -> bool {
    let kind = |at: Option<usize>| at.and_then(|at| c.tokens.get(at)).map(|t| t.kind);
    let is_before = |marks: &[u8]| {
        let before = kind(n.checked_sub(1));
        marks
            .iter()
            .any(|mark| before == Some(TokenKind::Mark(*mark)))
    };
    let word = n.checked_sub(1).and_then(|n| c.tokens.get(n));
    let word = word.filter(|t| t.kind == TokenKind::Name).map(|t| c.str(t));
    let ends = |at: usize| {
        let mark = kind(Some(at));
        matches!(mark, Some(TokenKind::Mark(b';' | b','))) || is_attribute(c, at)
    };
    match (kind(Some(n + 1)), brackets) {
        // `void (*NAME)(void)`
        (Some(TokenKind::Mark(b')')), 1) => {
            is_before(b"*") && kind(n.checked_sub(2)) == Some(TokenKind::Mark(b'('))
        }
        (Some(TokenKind::Mark(b'(')), 0) => {
            // `static NAME(x);` has no type, so it is a macro's.
            let has_type = word.is_some_and(|word| !["static", "extern"].contains(&word));
            let ends = |at| ends(at) || kind(Some(at)) == Some(TokenKind::Mark(b'{'));
            (has_type || is_before(b"*")) && past_brackets(c, n + 1).is_some_and(ends)
        }
        (_, 0) => ends(n + 1) && (word.is_some() || is_before(b"*},)")),
        _ => false,
    }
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

/// Each way an `#include` can name this file, whatever folders a build looks in.
fn endings(path: &str) -> impl Iterator<Item = &str> {
    let after = path
        .match_indices('/')
        .filter_map(|(at, _)| path.get(at + 1..));
    std::iter::once(path).chain(after)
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
    let mut by = BTreeMap::<&str, BTreeSet<&str>>::new();
    for (path, text) in &texts.c {
        for name in includes(text) {
            // Nobody knows which file a name that is a macro stands for.
            let name = name.map_or(list, without_dots);
            by.entry(name).or_default().insert(path);
        }
    }
    let (mut found, mut next) = (BTreeSet::new(), vec![list]);
    while let Some(path) = next.pop() {
        for includer in endings(path).filter_map(|name| by.remove(name)).flatten() {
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
