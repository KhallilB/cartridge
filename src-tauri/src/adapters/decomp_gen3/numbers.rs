//! The numbers each name can stand for, which may depend on the build.

use std::collections::BTreeMap;

use super::c_scan::{is_word, CSource, TokenKind};
use super::symbols::{Member, MemberNumber, Symbols, Value};

const MAX_DEPTH: usize = 16;
/// Past this many gaps between the numbers a name can have, it counts as unknown.
const MAX_RANGES: usize = 16;

/// Every number a name can have, as first and last of each run of them, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Numbers(Vec<(i64, i64)>);

/// What has been worked out already, so a long list is counted once.
#[derive(Debug, Default)]
pub(super) struct Counted {
    /// With how deep the search was, as one that fails there may not from further out.
    names: BTreeMap<String, (Option<Numbers>, usize)>,
    enums: BTreeMap<usize, Vec<Option<Numbers>>>,
}

impl Numbers {
    fn one(number: i64) -> Self {
        Self(vec![(number, number)])
    }

    /// The number, when it is the same in every build.
    fn only(&self) -> Option<i64> {
        match self.0.as_slice() {
            [(first, last)] if first == last => Some(*first),
            _ => None,
        }
    }

    pub fn highest(&self) -> Option<i64> {
        self.0.last().map(|(_, last)| *last)
    }

    pub fn meets(&self, other: &Self) -> bool {
        let meets = |(a, b): &(i64, i64)| other.0.iter().any(|(c, d)| a <= d && c <= b);
        self.0.iter().any(meets)
    }

    pub fn has(&self, number: i64) -> bool {
        self.meets(&Self::one(number))
    }

    fn joined(mut all: Vec<(i64, i64)>) -> Option<Self> {
        all.sort_unstable();
        let mut runs: Vec<(i64, i64)> = Vec::new();
        for (first, last) in all {
            match runs.last_mut() {
                Some(run) if first <= run.1.saturating_add(1) => run.1 = run.1.max(last),
                _ => runs.push((first, last)),
            }
        }
        (runs.len() <= MAX_RANGES).then_some(Self(runs))
    }

    fn or(mut self, other: Self) -> Option<Self> {
        self.0.extend(other.0);
        Self::joined(self.0)
    }

    pub fn plus(&self, other: &Self) -> Option<Self> {
        let mut sums = Vec::new();
        for (a, b) in &self.0 {
            for (c, d) in &other.0 {
                sums.push((a.checked_add(*c)?, b.checked_add(*d)?));
            }
        }
        Self::joined(sums)
    }

    pub fn next(&self) -> Option<Self> {
        self.plus(&Self::one(1))
    }

    fn negated(&self) -> Option<Self> {
        let turned = self.0.iter().rev();
        let turned = turned.map(|(a, b)| Some((b.checked_neg()?, a.checked_neg()?)));
        turned.collect::<Option<_>>().map(Self)
    }
}

impl Symbols {
    /// The number a name stands for, when it is the same in every build that has the name.
    pub fn number(&self, name: &str) -> Option<i64> {
        self.numbers(name)?.only()
    }

    /// Every number a name can have, or `None` when one isn't a plain sum of known numbers.
    pub fn numbers(&self, name: &str) -> Option<Numbers> {
        self.count(name, 0)
    }

    fn count(&self, name: &str, depth: usize) -> Option<Numbers> {
        // Long lists of `(BEFORE + 1)` are followed here, not by recursion.
        let (mut chain, mut at) = (Vec::new(), name);
        let mut found = loop {
            if let Some((known, before)) = self.counted.borrow().names.get(at) {
                if known.is_some() || *before <= depth {
                    break known.clone();
                }
            }
            chain.push(at);
            match self.one_before(at) {
                Some(before) if chain.len() <= self.all.len() => at = before,
                _ => {
                    let last = chain.pop();
                    let found = last.and_then(|last| self.values(last, depth));
                    self.keep(at, depth, &found);
                    break found;
                }
            }
        };
        for name in chain.into_iter().rev() {
            found = found.and_then(|n| n.next());
            self.keep(name, depth, &found);
        }
        found
    }

    fn keep(&self, name: &str, depth: usize, found: &Option<Numbers>) {
        let mut counted = self.counted.borrow_mut();
        counted.names.insert(name.into(), (found.clone(), depth));
    }

    /// `BEFORE`, for a name whose one value is `(BEFORE + 1)`.
    fn one_before(&self, name: &str) -> Option<&str> {
        let values = &self.all.get(name)?.values;
        let (Some(Value::Written(value)), 1) = (values.first(), values.len()) else {
            return None;
        };
        let before = value.strip_prefix("( ")?.strip_suffix(" + 1 )")?;
        (before.bytes().all(is_word) && self.has(before)).then_some(before)
    }

    fn values(&self, name: &str, depth: usize) -> Option<Numbers> {
        let mut all: Option<Numbers> = None;
        for value in &self.all.get(name)?.values {
            let these = match value {
                Value::Written(text) => self.sum(text, depth),
                Value::Member(list, at) => self.member(*list, *at, depth),
            }?;
            all = match all {
                Some(all) => Some(all.or(these)?),
                None => Some(these),
            };
        }
        all
    }

    fn member(&self, list: usize, at: usize, depth: usize) -> Option<Numbers> {
        let is_new = !self.counted.borrow().enums.contains_key(&list);
        if is_new {
            self.count_enum(list, depth);
        }
        self.counted.borrow().enums.get(&list)?.get(at)?.clone()
    }

    fn count_enum(&self, list: usize, depth: usize) {
        // Kept as it goes, since a value can name an earlier member.
        self.counted.borrow_mut().enums.insert(list, Vec::new());
        let mut next = Some(Numbers::one(0));
        for member in self.enums.get(list).into_iter().flatten() {
            let this = match &member.number {
                MemberNumber::Next => next.clone(),
                MemberNumber::Set(value) => self.sum(value, depth),
                MemberNumber::Unknown => None,
            };
            let after = this.as_ref().and_then(Numbers::next);
            next = match (after, next) {
                (Some(after), Some(without)) if member.optional => after.or(without),
                (after, _) if !member.optional => after,
                _ => None,
            };
            let mut counted = self.counted.borrow_mut();
            counted.enums.entry(list).or_default().push(this);
        }
    }

    /// The number a written name or sum stands for, when it is the same in every build.
    pub fn written(&self, text: &str) -> Option<i64> {
        match self.has(text) {
            true => self.number(text),
            false => self.sum(text, 0)?.only(),
        }
    }

    /// Whether a build could give two written numbers one value. `None` when nobody can tell.
    pub fn are_same(&self, a: &str, b: &str) -> Option<bool> {
        let less = |text: &'_ str| text.strip_suffix(" - 1").map(str::to_string);
        if let (Some(a), Some(b)) = (less(a), less(b)) {
            return self.are_same(&a, &b);
        }
        let written = |text: &str| match self.has(text) {
            true => self.numbers(text),
            false => self.sum(text, 0),
        };
        let (x, y) = (written(a)?, written(b)?);
        Some(x.meets(&y))
    }

    fn sum(&self, value: &str, depth: usize) -> Option<Numbers> {
        if depth > MAX_DEPTH {
            return None;
        }
        let source = CSource::scan("", value).ok()?;
        let (mut total, mut minus, mut want_value) = (Numbers::one(0), false, true);
        // A minus before a bracket would need real grouping.
        let may_take_away = !value.contains('(') || self.simple(value);
        for token in &source.tokens {
            let word = source.str(token);
            let number = match token.kind {
                TokenKind::Mark(b'(' | b')') => continue,
                TokenKind::Mark(b'+') if !want_value => {
                    (minus, want_value) = (false, true);
                    continue;
                }
                TokenKind::Mark(b'-') if may_take_away => {
                    // A second one in a row turns the number back.
                    (minus, want_value) = (!(want_value && minus), true);
                    continue;
                }
                TokenKind::Number if want_value => Numbers::one(parse_number(word)?),
                TokenKind::Name if want_value => self.count(word, depth + 1)?,
                _ => return None,
            };
            let number = if minus { number.negated()? } else { number };
            total = total.plus(&number)?;
            (minus, want_value) = (false, false);
        }
        (!want_value).then_some(total)
    }

    /// Whether a build could give both names the same number, as far as both are known.
    pub fn may_be_same(&self, a: &str, b: &str) -> bool {
        let (Some(x), Some(y)) = (self.numbers(a), self.numbers(b)) else {
            return false;
        };
        x.meets(&y) && !self.is_above(a, b) && !self.is_above(b, a)
    }

    /// Whether `a` counts up from `b`, so it is higher in every build that has both.
    fn is_above(&self, a: &str, b: &str) -> bool {
        let only = |name: &str| {
            let values = &self.all.get(name)?.values;
            values.first().filter(|_| values.len() == 1)
        };
        let below = only(b);
        let (mut at, mut higher) = (a.to_string(), false);
        for _ in 0..MAX_DEPTH {
            if at == b {
                return higher;
            }
            let text = match only(&at) {
                Some(Value::Written(text)) => text,
                Some(Value::Member(list, n)) => {
                    let members = self.enums.get(*list).map_or(&[][..], Vec::as_slice);
                    let upto = members.get(..=*n).unwrap_or_default();
                    let is_next = |m: &Member| matches!(m.number, MemberNumber::Next);
                    let start = upto.iter().rposition(|m| !is_next(m)).unwrap_or(0);
                    if let Some(Value::Member(l, m)) = below {
                        if l == list && (start..*n).contains(m) {
                            return true;
                        }
                    }
                    match members.get(start) {
                        Some(Member {
                            number: MemberNumber::Set(text),
                            optional,
                        }) if !optional || start == *n => {
                            higher |= start < *n;
                            text
                        }
                        _ => return false,
                    }
                }
                None => return false,
            };
            let Some((name, plus)) = name_plus(text) else {
                return false;
            };
            higher |= plus > 0;
            at = name;
        }
        false
    }

    /// Only an outer pair of brackets.
    fn simple(&self, value: &str) -> bool {
        let inside = value
            .trim()
            .strip_prefix('(')
            .and_then(|v| v.strip_suffix(')'));
        inside.is_some_and(|v| !v.contains(['(', ')']))
    }
}

/// `NAME + 2`, in any brackets, as the name and what is added.
fn name_plus(value: &str) -> Option<(String, i64)> {
    let source = CSource::scan("", value).ok()?;
    let (mut name, mut plus) = (None, 0_i64);
    for token in &source.tokens {
        match token.kind {
            TokenKind::Mark(b'(' | b')' | b'+') => {}
            TokenKind::Name if name.is_none() => name = Some(source.str(token).to_string()),
            TokenKind::Number => plus = plus.checked_add(parse_number(source.str(token))?)?,
            _ => return None,
        }
    }
    Some((name?, plus))
}

pub(super) fn parse_number(word: &str) -> Option<i64> {
    let word = word.trim_end_matches(['u', 'U', 'l', 'L']);
    let hex = word.strip_prefix("0x").or_else(|| word.strip_prefix("0X"));
    let (digits, base) = match (hex, word.strip_prefix('0')) {
        (Some(hex), _) => (hex, 16),
        (None, Some(octal)) if !octal.is_empty() => (octal, 8),
        _ => (word, 10),
    };
    let plain = digits.bytes().all(|b| b.is_ascii_hexdigit());
    plain.then(|| i64::from_str_radix(digits, base).ok())?
}

#[cfg(test)]
#[path = "numbers_tests.rs"]
mod tests;
