//! Works out a number as C writes it, such as `(1 << 3 | FLAG)`.

use super::c_scan::{CSource, TokenKind};
use super::numbers::{parse_number, Numbers};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Open,
    Negate,
    Invert,
    Not,
    /// Fits the number in this many bits, with or without a sign.
    Cast(u32, bool),
    Two(&'static str),
    /// `?`, and `:` once its first side is read.
    If,
    Else,
}

/// Those of two marks come first, so `<<` isn't read as `<`.
const TWO: &[(&str, u8)] = &[
    ("<<", 9),
    (">>", 9),
    ("<=", 8),
    (">=", 8),
    ("==", 7),
    ("!=", 7),
    ("&&", 3),
    ("||", 2),
    ("*", 11),
    ("/", 11),
    ("%", 11),
    ("+", 10),
    ("-", 10),
    ("<", 8),
    (">", 8),
    ("&", 6),
    ("^", 5),
    ("|", 4),
];

impl Op {
    /// How tightly it holds what is next to it.
    fn holds(self) -> u8 {
        match self {
            Op::Open | Op::If => 0,
            Op::Else => 1,
            Op::Two(mark) => TWO.iter().find(|(m, _)| *m == mark).map_or(0, |(_, h)| *h),
            Op::Negate | Op::Invert | Op::Not | Op::Cast(..) => 12,
        }
    }
}

/// Values and marks still to be used. A value nobody knows is `None`.
#[derive(Default)]
struct Sum {
    values: Vec<Option<Numbers>>,
    ops: Vec<Op>,
}

/// Every number this can stand for. `known` gives what a name stands for.
pub(super) fn work_out(
    text: &str,
    known: &mut dyn FnMut(&str) -> Option<Numbers>,
) -> Option<Numbers> {
    let source = CSource::scan("", text).ok()?;
    let (mut sum, mut want_value) = (Sum::default(), true);
    let mut left = source.tokens.as_slice();
    while let Some((token, rest)) = left.split_first() {
        left = rest;
        let word = source.str(token);
        match token.kind {
            TokenKind::Number if want_value => {
                sum.values.push(parse_number(word).map(Numbers::one));
                want_value = false;
            }
            TokenKind::Name if want_value => {
                sum.values.push(known(word));
                want_value = false;
            }
            TokenKind::Mark(b'(') if want_value => {
                let names = rest
                    .iter()
                    .take_while(|t| t.kind == TokenKind::Name)
                    .count();
                let words: Vec<_> = rest.iter().take(names).map(|t| source.str(t)).collect();
                let closed = rest
                    .get(names)
                    .is_some_and(|t| t.kind == TokenKind::Mark(b')'));
                let cast = cast_to(&words).filter(|_| closed);
                left = rest.get(cast.map_or(0, |_| names + 1)..)?;
                sum.ops.push(cast.unwrap_or(Op::Open));
            }
            TokenKind::Mark(b')') if !want_value => sum.close()?,
            TokenKind::Mark(b'-') if want_value => sum.ops.push(Op::Negate),
            TokenKind::Mark(b'~') if want_value => sum.ops.push(Op::Invert),
            TokenKind::Mark(b'!') if want_value => sum.ops.push(Op::Not),
            TokenKind::Mark(b'+') if want_value => {}
            TokenKind::Mark(b'?') if !want_value => {
                sum.settle(2)?;
                sum.ops.push(Op::If);
                want_value = true;
            }
            TokenKind::Mark(b':') if !want_value => {
                sum.settle(1)?;
                (sum.ops.pop()? == Op::If).then_some(())?;
                sum.ops.push(Op::Else);
                want_value = true;
            }
            TokenKind::Mark(_) if !want_value => {
                let next = rest.first().map_or("", |t| source.str(t));
                let is = |mark: &str| {
                    mark.strip_prefix(word)
                        .is_some_and(|m| m.is_empty() || m == next)
                };
                let (mark, holds) = TWO.iter().find(|(mark, _)| is(mark))?;
                left = rest.get(mark.len() - 1..)?;
                sum.settle(*holds)?;
                sum.ops.push(Op::Two(mark));
                want_value = true;
            }
            _ => return None,
        }
    }
    if want_value {
        return None;
    }
    sum.settle(1)?;
    let whole = sum.ops.is_empty() && sum.values.len() == 1;
    sum.values.pop().flatten().filter(|_| whole)
}

impl Sum {
    /// Uses each mark that holds at least this tightly.
    fn settle(&mut self, least: u8) -> Option<()> {
        while let Some(op) = self.ops.pop_if(|op| op.holds() >= least) {
            let last = self.values.pop()?;
            let value = match op {
                Op::Open | Op::If => return None,
                Op::Negate => last.and_then(|n| n.negated()),
                Op::Invert => last.and_then(|n| n.only()).map(|n| Numbers::one(!n)),
                Op::Not => last
                    .and_then(|n| n.only())
                    .map(|n| Numbers::one(i64::from(n == 0))),
                Op::Cast(bits, signed) => last.filter(|n| fits(n, bits, signed)),
                Op::Two(mark) => {
                    let first = self.values.pop()?;
                    first.zip(last).and_then(|(a, b)| two(mark, &a, &b))
                }
                Op::Else => {
                    let (first, test) = (self.values.pop()?, self.values.pop()?);
                    match test.and_then(|n| n.only()) {
                        Some(0) => last,
                        Some(_) => first,
                        // Only a build knows which.
                        None => first.zip(last).and_then(|(a, b)| a.or(b)),
                    }
                }
            };
            // Past 32 bits it starts again from the other end.
            self.values
                .push(value.filter(|n| n.within(i32::MIN.into(), u32::MAX.into())));
        }
        Some(())
    }

    fn close(&mut self) -> Option<()> {
        self.settle(1)?;
        (self.ops.pop()? == Op::Open).then_some(())
    }
}

fn two(mark: &str, a: &Numbers, b: &Numbers) -> Option<Numbers> {
    match mark {
        "+" => return a.plus(b),
        "-" => return a.plus(&b.negated()?),
        _ => {}
    }
    let (a, b) = (a.only()?, b.only()?);
    // A number below zero is a large one where the other has no sign.
    let by_size = matches!(
        mark,
        "/" | "%" | ">>" | "<" | ">" | "<=" | ">=" | "==" | "!="
    );
    if by_size && (a < 0 || b < 0) {
        return None;
    }
    let bits = u32::try_from(b).ok().filter(|b| *b < 32);
    let answer = match mark {
        "*" => a.checked_mul(b)?,
        "/" => a.checked_div(b)?,
        "%" => a.checked_rem(b)?,
        "<<" => a.checked_mul(1_i64.checked_shl(bits?)?)?,
        ">>" => a.checked_shr(bits?)?,
        "&" => a & b,
        "^" => a ^ b,
        "|" => a | b,
        "<" => i64::from(a < b),
        ">" => i64::from(a > b),
        "<=" => i64::from(a <= b),
        ">=" => i64::from(a >= b),
        "==" => i64::from(a == b),
        "!=" => i64::from(a != b),
        "&&" => i64::from(a != 0 && b != 0),
        "||" => i64::from(a != 0 || b != 0),
        _ => return None,
    };
    Some(Numbers::one(answer))
}

/// The type in `(u8)`, or `None` when it isn't one everybody has.
fn cast_to(words: &[&str]) -> Option<Op> {
    let words: Vec<_> = words.iter().filter(|w| **w != "const").copied().collect();
    let (bits, signed) = match words.as_slice() {
        ["u8" | "bool8" | "uint8_t"] | ["unsigned", "char"] => (8, false),
        ["s8" | "int8_t"] | ["signed", "char"] => (8, true),
        ["u16" | "bool16" | "uint16_t"] | ["unsigned", "short"] => (16, false),
        ["s16" | "int16_t" | "short"] => (16, true),
        ["u32" | "bool32" | "uint32_t" | "unsigned"] | ["unsigned", "int" | "long"] => (32, false),
        ["s32" | "int32_t" | "int" | "long"] => (32, true),
        _ => return None,
    };
    Some(Op::Cast(bits, signed))
}

fn fits(numbers: &Numbers, bits: u32, signed: bool) -> bool {
    let whole = 1_i64 << bits;
    let (first, end) = if signed {
        (-whole / 2, whole / 2)
    } else {
        (0, whole)
    };
    numbers.within(first, end - 1)
}
