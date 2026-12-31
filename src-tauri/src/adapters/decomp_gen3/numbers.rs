//! The number each name stands for, where that is the same in every build.

use super::c_scan::{is_word, CSource, TokenKind};
use super::symbols::Symbols;

const MAX_DEPTH: usize = 16;
/// Sums of sums double at every step, so depth alone doesn't bound the work.
const MAX_STEPS: usize = 20_000;

impl Symbols {
    /// The number a name stands for, or `None` when it isn't a plain sum of known numbers.
    pub fn number(&self, name: &str) -> Option<i64> {
        if let Some(known) = self.numbers.borrow().get(name) {
            return *known;
        }
        let mut steps = MAX_STEPS;
        let number = self.number_at(name, 0, &mut steps);
        self.numbers.borrow_mut().insert(name.into(), number);
        number
    }

    fn number_at(&self, name: &str, depth: usize, steps: &mut usize) -> Option<i64> {
        // An enum counts up through every earlier name, so follow that chain without recursion.
        let (mut name, mut added) = (name, 0_i64);
        loop {
            *steps = steps.checked_sub(1)?;
            let known = self.all.get(name)?;
            if known.depends {
                return None;
            }
            let value = known.value.as_deref()?;
            let next = value
                .strip_prefix('(')
                .and_then(|v| v.strip_suffix(" + 1)"));
            match next.filter(|n| n.bytes().all(is_word) && self.has(n)) {
                Some(before) if added < self.all.len() as i64 => {
                    added += 1;
                    name = before;
                }
                _ => return self.sum(value, depth, steps)?.checked_add(added),
            }
        }
    }

    fn sum(&self, value: &str, depth: usize, steps: &mut usize) -> Option<i64> {
        if depth > MAX_DEPTH {
            return None;
        }
        let source = CSource::scan(value).ok()?;
        let (mut total, mut sign, mut want_value) = (0_i64, 1_i64, true);
        for token in &source.tokens {
            let word = source.str(token);
            let number = match token.kind {
                TokenKind::Mark(b'(' | b')') => continue,
                TokenKind::Mark(b'+') if !want_value => {
                    (sign, want_value) = (1, true);
                    continue;
                }
                // A minus before a bracket would need real grouping.
                TokenKind::Mark(b'-') if !value.contains('(') || self.simple(value) => {
                    (sign, want_value) = (-1, true);
                    continue;
                }
                TokenKind::Number if want_value => parse_number(word)?,
                TokenKind::Name if want_value => self.number_at(word, depth + 1, steps)?,
                _ => return None,
            };
            total = total.checked_add(sign.checked_mul(number)?)?;
            want_value = false;
        }
        (!want_value).then_some(total)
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
