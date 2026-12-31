//! What a C value says, only when nothing in it would be lost by writing it again.

use super::c_scan::{CSource, Token, TokenKind};

/// The value as written, unless a comment is inside it.
pub(super) fn whole<'a>(c: &CSource<'a>, tokens: &[Token]) -> Option<&'a str> {
    let gaps = tokens.windows(2).all(|pair| match pair {
        [a, b] => {
            let gap = c.text.get(a.span.end..b.span.start);
            gap.is_some_and(|gap| gap.trim().is_empty())
        }
        _ => false,
    });
    let raw = c
        .text
        .get(tokens.first()?.span.start..tokens.last()?.span.end)?;
    gaps.then_some(raw)
}

pub(super) fn name<'a>(c: &CSource<'a>, tokens: &[Token]) -> Option<&'a str> {
    match tokens {
        [one] if one.kind == TokenKind::Name => Some(c.str(one)),
        _ => None,
    }
}

/// `A | B`, `{A, B}` or `0`, and nothing else.
pub(super) fn names<'a>(c: &CSource<'a>, tokens: &[Token]) -> Option<Vec<&'a str>> {
    if whole(c, tokens)? == "0" {
        return Some(Vec::new());
    }
    let (inside, between) = match tokens {
        [open, inside @ .., close]
            if open.kind == TokenKind::Mark(b'{') && close.kind == TokenKind::Mark(b'}') =>
        {
            let ends = inside.split_last();
            let ends = ends.filter(|(last, _)| last.kind == TokenKind::Mark(b','));
            (ends.map_or(inside, |(_, rest)| rest), b',')
        }
        _ => (tokens, b'|'),
    };
    if inside.is_empty() {
        return Some(Vec::new());
    }
    inside
        .split(|t| t.kind == TokenKind::Mark(between))
        .map(|one| name(c, one))
        .collect()
}

/// The function and the literals of `_("...")`.
pub(super) fn text<'a>(c: &CSource<'a>, tokens: &[Token]) -> Option<(&'a str, &'a str)> {
    let [function, open, literals @ .., close] = tokens else {
        return None;
    };
    whole(c, tokens)?;
    let is_text = open.kind == TokenKind::Mark(b'(')
        && close.kind == TokenKind::Mark(b')')
        && literals.iter().all(|t| t.kind == TokenKind::Text);
    let function = name(c, std::slice::from_ref(function))?;
    let known = matches!(function, "_" | "COMPOUND_STRING");
    (is_text && known).then_some((function, whole(c, literals)?))
}

pub(super) fn switch(c: &CSource<'_>, tokens: &[Token]) -> Option<bool> {
    match name(c, tokens)? {
        "TRUE" => Some(true),
        "FALSE" => Some(false),
        _ => None,
    }
}
