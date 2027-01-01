//! Splits C into tokens so braces in comments, strings and `#if` branches can't mislead an edit.

use std::collections::BTreeSet;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TokenKind {
    Name,
    Number,
    Text,
    Char,
    Mark(u8),
    /// A whole `#` line, with its continuation lines.
    Directive,
}

/// Whether the build takes in the lines a token is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Built {
    Always,
    /// It follows a condition only the build knows.
    Maybe,
    /// Inside `#if 0`, or the other side of `#if 1`.
    Never,
}

#[derive(Debug, Clone)]
pub(super) struct Token {
    pub kind: TokenKind,
    pub span: Range<usize>,
    /// How many `#if`s the token is inside, not counting a whole-file include guard.
    pub conditions: usize,
    pub built: Built,
}

#[derive(Debug)]
pub(super) struct CSource<'a> {
    pub path: &'a str,
    pub text: &'a str,
    pub tokens: Vec<Token>,
}

/// Why a file couldn't be split into tokens, and where.
pub(super) type ScanError = (usize, &'static str);

impl<'a> CSource<'a> {
    pub fn scan(path: &'a str, text: &'a str) -> Result<Self, ScanError> {
        let mut scan = Scan { text, at: 0 };
        let mut tokens = Vec::new();
        let mut line_has_token = false;
        while let Some(byte) = scan.peek(0) {
            let start = scan.at;
            let kind = match byte {
                b'\n' => {
                    line_has_token = false;
                    scan.at += 1;
                    continue;
                }
                _ if byte.is_ascii_whitespace() => {
                    scan.at += 1;
                    continue;
                }
                b'/' if scan.comment()? => continue,
                b'#' if !line_has_token => {
                    scan.directive()?;
                    TokenKind::Directive
                }
                b'"' => {
                    scan.quoted(b'"')?;
                    TokenKind::Text
                }
                b'\'' => {
                    scan.quoted(b'\'')?;
                    TokenKind::Char
                }
                b'0'..=b'9' => {
                    scan.word();
                    TokenKind::Number
                }
                _ if is_word(byte) => {
                    scan.word();
                    TokenKind::Name
                }
                _ => {
                    scan.at += 1;
                    TokenKind::Mark(byte)
                }
            };
            line_has_token = true;
            tokens.push(Token {
                kind,
                span: start..scan.at,
                conditions: 0,
                built: Built::Always,
            });
        }
        let mut source = Self { path, text, tokens };
        source.count_conditions()?;
        source.mark_built();
        Ok(source)
    }

    pub fn str(&self, token: &Token) -> &'a str {
        self.text.get(token.span.clone()).unwrap_or_default()
    }

    /// The tokens after `#`, such as `define`, `NAME` and its value.
    pub fn directive(&self, token: &Token) -> Option<(&'a str, &'a str)> {
        let line = self
            .str(token)
            .strip_prefix('#')?
            .trim_start_matches([' ', '\t']);
        let end = line.bytes().position(|b| !is_word(b)).unwrap_or(line.len());
        line.split_at_checked(end)
    }

    /// The names a token holds; a `#` line can hold several.
    pub fn names_in(&self, token: &Token) -> Vec<&'a str> {
        match token.kind {
            TokenKind::Name => vec![self.str(token)],
            TokenKind::Directive => {
                let line = self.str(token).trim_start_matches('#');
                let words = |line: &'a str| {
                    line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                        .collect()
                };
                CSource::scan("", line).map_or_else(
                    |_| words(line),
                    |c| c.tokens.iter().map(|t| c.str(t)).collect(),
                )
            }
            _ => Vec::new(),
        }
    }

    /// How surely the build has a mention of `name`, or `None` when no build does.
    pub fn mentions(&self, name: &str) -> Option<Built> {
        let (mut found, mut surest) = (Vec::new(), None);
        for (n, token) in self.tokens.iter().enumerate() {
            let line = (token.kind == TokenKind::Directive).then(|| self.directive(token));
            // Asking whether a name is defined doesn't define it.
            let asks = line.flatten().is_some_and(|(word, _)| word != "define");
            if token.built == Built::Never || asks {
                continue;
            }
            if let Some(name) = self.names_in(token).into_iter().find(|n| *n == name) {
                found.push((n, name));
                surest = surest.min(Some(token.built)).or(Some(token.built));
            }
        }
        if self.in_every_build(&found).contains(name) {
            return Some(Built::Always);
        }
        surest
    }

    /// Which names every build has, such as one that both sides of an `#if` define.
    /// `found` gives each name with its token's number, in order.
    pub fn in_every_build(&self, found: &[(usize, &'a str)]) -> BTreeSet<&'a str> {
        let (mut found, mut open) = (found.iter().peekable(), Vec::new());
        let mut here = BTreeSet::new();
        for (n, token) in self.tokens.iter().enumerate() {
            while let Some((_, name)) = found.next_if(|(at, _)| *at == n) {
                here.insert(*name);
            }
            let line = (token.kind == TokenKind::Directive).then(|| self.directive(token));
            match line.flatten() {
                Some((word, rest)) if word.starts_with("if") => {
                    open.push(Sides {
                        outside: std::mem::take(&mut here),
                        now: token.built,
                        default: default_name(word, rest),
                        ..Sides::default()
                    });
                }
                Some((word, _)) if word.starts_with("el") => {
                    if let Some(sides) = open.last_mut() {
                        sides.end_side(std::mem::take(&mut here));
                        sides.now = token.built;
                        sides.has_else |= word == "else";
                    }
                }
                Some(("endif", _)) => {
                    if let Some(mut sides) = open.pop() {
                        sides.end_side(std::mem::take(&mut here));
                        here = sides.known_after();
                    }
                }
                _ => {}
            }
        }
        here
    }

    fn count_conditions(&mut self) -> Result<(), ScanError> {
        let guard = self.has_include_guard();
        let mut depth = 0_usize;
        let mut depths = Vec::with_capacity(self.tokens.len());
        for token in &self.tokens {
            let word = (token.kind == TokenKind::Directive)
                .then(|| self.directive(token))
                .flatten()
                .map_or("", |(word, _)| word);
            if word == "endif" {
                depth = depth
                    .checked_sub(1)
                    .ok_or((token.span.start, "#endif without #if"))?;
            }
            depths.push(depth.saturating_sub(usize::from(guard)));
            if word.starts_with("if") {
                depth += 1;
            }
        }
        if depth != 0 {
            return Err((self.text.len(), "#if without #endif"));
        }
        for (token, depth) in self.tokens.iter_mut().zip(depths) {
            token.conditions = depth;
        }
        Ok(())
    }

    fn mark_built(&mut self) {
        let mut branches = Vec::new();
        if self.has_include_guard() {
            branches.push(Branch::inside(Built::Always));
        }
        let mut all = Vec::with_capacity(self.tokens.len());
        for (n, token) in self.tokens.iter().enumerate() {
            let line = (token.kind == TokenKind::Directive).then(|| self.directive(token));
            match line.flatten() {
                Some((word, _)) if word.starts_with("if") && n == 0 && !branches.is_empty() => {}
                Some((word, rest)) if word.starts_with("if") => {
                    let around = branches.last().map_or(Built::Always, Branch::built);
                    let mut branch = Branch::inside(around);
                    branch.enter(if word == "if" { rest } else { "?" });
                    branches.push(branch);
                }
                Some(("endif", _)) => drop(branches.pop()),
                Some(("else", _)) => branches
                    .iter_mut()
                    .last()
                    .into_iter()
                    .for_each(|b| b.enter("1")),
                Some((word, rest)) if word.starts_with("elif") => {
                    let rest = if word == "elif" { rest } else { "?" };
                    branches
                        .iter_mut()
                        .last()
                        .into_iter()
                        .for_each(|b| b.enter(rest));
                }
                _ => {}
            }
            all.push(branches.last().map_or(Built::Always, Branch::built));
        }
        for (token, built) in self.tokens.iter_mut().zip(all) {
            token.built = built;
        }
    }

    fn has_include_guard(&self) -> bool {
        let line = |token: Option<&Token>| {
            let (word, rest) = self.directive(token?)?;
            Some((word, rest.split_whitespace().next().unwrap_or_default()))
        };
        let (first, second) = (line(self.tokens.first()), line(self.tokens.get(1)));
        let named = matches!((first, second), (Some(("ifndef", a)), Some(("define", b))) if a == b);
        let mut depth = 0_usize;
        named
            && self.tokens.iter().enumerate().all(|(n, token)| {
                let word = (token.kind == TokenKind::Directive)
                    .then(|| self.directive(token))
                    .flatten()
                    .map_or("", |(word, _)| word);
                if word.starts_with("if") {
                    depth += 1;
                } else if word == "endif" {
                    depth = depth.saturating_sub(1);
                } else if word.starts_with("el") && depth == 1 {
                    return false;
                }
                depth > 0 || n + 1 == self.tokens.len()
            })
    }
}

/// One `#if` and the side of it being read.
struct Branch {
    now: Built,
    /// The surest of the sides already passed.
    before: Built,
    /// The same for the lines the whole `#if` is on.
    around: Built,
}

impl Branch {
    fn inside(around: Built) -> Self {
        Self {
            now: Built::Always,
            before: Built::Never,
            around,
        }
    }

    fn built(&self) -> Built {
        self.now.max(self.around)
    }

    /// Goes on to a side with this condition.
    fn enter(&mut self, condition: &str) {
        let end = condition.find("//").or_else(|| condition.find("/*"));
        let condition = condition.get(..end.unwrap_or(condition.len()));
        self.now = match (condition.unwrap_or_default().trim(), self.before) {
            ("0" | "(0)", _) | (_, Built::Always) => Built::Never,
            ("1" | "(1)", Built::Never) => Built::Always,
            _ => Built::Maybe,
        };
        self.before = self.before.min(self.now);
    }
}

/// One `#if`, and the names its sides define.
struct Sides<'a> {
    outside: BTreeSet<&'a str>,
    /// In every side so far that a build can take.
    shared: Option<BTreeSet<&'a str>>,
    now: Built,
    has_else: bool,
    always_taken: bool,
    /// `X` in `#ifndef X`, until its side ends without defining it.
    default: Option<&'a str>,
}

impl Default for Sides<'_> {
    fn default() -> Self {
        Self {
            outside: BTreeSet::new(),
            shared: None,
            now: Built::Maybe,
            has_else: false,
            always_taken: false,
            default: None,
        }
    }
}

impl<'a> Sides<'a> {
    fn end_side(&mut self, names: BTreeSet<&'a str>) {
        self.default = self
            .default
            .filter(|x| self.shared.is_some() || names.contains(x));
        if self.now == Built::Never {
            return;
        }
        self.always_taken |= self.now == Built::Always;
        self.shared = Some(match self.shared.take() {
            Some(before) => before.intersection(&names).copied().collect(),
            None => names,
        });
    }

    fn known_after(self) -> BTreeSet<&'a str> {
        let mut known = self.outside;
        known.extend(self.default);
        if self.has_else || self.always_taken {
            known.extend(self.shared.unwrap_or_default());
        }
        known
    }
}

/// `X` in `#ifndef X` or `#if !defined(X)`: defining it there means it is always defined.
fn default_name<'a>(word: &str, rest: &'a str) -> Option<&'a str> {
    let end = rest.find("//").or_else(|| rest.find("/*"));
    let rest = rest.get(..end.unwrap_or(rest.len()))?.trim();
    let name = match word {
        "ifndef" => rest,
        "if" => {
            let asked = rest.strip_prefix('!')?.trim_start();
            asked.strip_prefix("defined")?
        }
        _ => return None,
    };
    let name = name.trim_matches(|c: char| c.is_whitespace() || matches!(c, '(' | ')'));
    is_name(name).then_some(name)
}

pub(super) fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Whether a name read from a file is safe to write into another.
pub(super) fn is_name(name: &str) -> bool {
    let first = name.bytes().next();
    first.is_some_and(|b| !b.is_ascii_digit()) && name.bytes().all(is_word)
}

struct Scan<'a> {
    text: &'a str,
    at: usize,
}

impl Scan<'_> {
    fn peek(&self, ahead: usize) -> Option<u8> {
        self.text
            .as_bytes()
            .get(self.at.checked_add(ahead)?)
            .copied()
    }

    fn word(&mut self) {
        while self.peek(0).is_some_and(is_word) {
            self.at += 1;
        }
    }

    /// Skips a comment, if there is one here.
    fn comment(&mut self) -> Result<bool, ScanError> {
        let rest = self.text.get(self.at..).unwrap_or_default();
        if rest.starts_with("//") {
            self.at += rest.find('\n').unwrap_or(rest.len());
            return Ok(true);
        }
        let Some(inside) = rest.strip_prefix("/*") else {
            return Ok(false);
        };
        let end = inside.find("*/").ok_or((self.at, "a comment never ends"))?;
        self.at += end + 4;
        Ok(true)
    }

    fn quoted(&mut self, quote: u8) -> Result<(), ScanError> {
        let start = self.at;
        self.at += 1;
        loop {
            match self.peek(0) {
                Some(b'\\') => self.at += 2,
                Some(b'\n') | None => return Err((start, "a quote never ends")),
                Some(byte) => {
                    self.at += 1;
                    if byte == quote {
                        return Ok(());
                    }
                }
            }
        }
    }

    fn directive(&mut self) -> Result<(), ScanError> {
        while let Some(byte) = self.peek(0) {
            match byte {
                b'\n' => break,
                b'\\' if self.peek(1) == Some(b'\r') && self.peek(2) == Some(b'\n') => self.at += 3,
                b'\\' if self.peek(1).is_some_and(|b| b.is_ascii()) => self.at += 2,
                b'/' if self.comment()? => {}
                // `#error don't` is fine, so a quote only counts when it closes on this line.
                b'"' => {
                    let from = self.at;
                    if self.quoted(b'"').is_err() {
                        self.at = from + 1;
                    }
                }
                _ => self.at += 1,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "c_scan_tests.rs"]
mod tests;
