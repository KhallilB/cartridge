//! Edits JSON in place. serde_json finds every span, so there is no second JSON parser to trust.

use std::fmt;
use std::ops::Range;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use serde_json::Value;

use super::edit::{indent_at, newline, Edits};
use super::problem::{problem, Details};
use crate::sdk::WorkspaceResult;

/// An object's members in file order.
pub(super) struct Object<'a> {
    raw: &'a str,
    pub members: Vec<(String, &'a RawValue)>,
}

struct Members<'a>(Vec<(String, &'a RawValue)>);

impl<'de: 'a, 'a> Deserialize<'de> for Members<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct InOrder;
        impl<'de> Visitor<'de> for InOrder {
            type Value = Vec<(String, &'de RawValue)>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut members: Self::Value = Vec::new();
                let mut seen = std::collections::BTreeSet::new();
                while let Some((key, value)) = map.next_entry::<String, &'de RawValue>()? {
                    if !seen.insert(key.clone()) {
                        return Err(serde::de::Error::custom(format!("\"{key}\" is here twice")));
                    }
                    members.push((key, value));
                }
                Ok(members)
            }
        }
        deserializer.deserialize_map(InOrder).map(Members)
    }
}

/// Where `part` sits in `text`. `part` must be borrowed from it.
fn span_in(text: &str, part: &str) -> Option<Range<usize>> {
    let start = (part.as_ptr() as usize).checked_sub(text.as_ptr() as usize)?;
    let end = start.checked_add(part.len())?;
    (text.get(start..end)? == part).then_some(start..end)
}

fn malformed(
    path: &str,
    text: &str,
    part: &str,
    error: &serde_json::Error,
) -> crate::sdk::AuthoringDiagnostic {
    // A nested value's error counts lines from where that value starts.
    let first = span_in(text, part).map_or(1, |s| super::problem::line_of(text, s.start));
    let line = first.saturating_add(error.line()).saturating_sub(1).max(1);
    problem(
        "MALFORMED_JSON",
        None,
        format!("{path}:{line}: {error}"),
        "Fix the JSON at this line, then try again.",
    )
    .with("file", path)
    .with("line", line)
    .with("column", error.column())
}

/// One JSON file whose syntax has been checked from start to end.
#[derive(Clone, Copy)]
pub(super) struct Json<'a> {
    pub path: &'a str,
    pub text: &'a str,
}

impl<'a> Json<'a> {
    pub fn root(self) -> WorkspaceResult<Object<'a>> {
        serde_json::from_str::<&RawValue>(self.text)
            .map_err(|e| vec![malformed(self.path, self.text, self.text, &e)])?;
        self.object(self.text)
    }

    pub fn object(self, raw: &'a str) -> WorkspaceResult<Object<'a>> {
        serde_json::from_str::<Members<'a>>(raw)
            .map(|m| Object { raw, members: m.0 })
            .map_err(|e| vec![malformed(self.path, self.text, raw, &e)])
    }

    pub fn array(self, raw: &'a str) -> WorkspaceResult<Vec<&'a str>> {
        serde_json::from_str::<Vec<&'a RawValue>>(raw)
            .map(|items| items.into_iter().map(RawValue::get).collect())
            .map_err(|e| vec![malformed(self.path, self.text, raw, &e)])
    }

    fn span(self, part: &str) -> Option<Range<usize>> {
        span_in(self.text, part)
    }

    /// Changes a member's value, or adds the member after the last one.
    pub fn set(
        self,
        edits: &mut Edits,
        object: &Object<'a>,
        key: &str,
        value: &Value,
    ) -> Option<()> {
        if let Some(raw) = object.raw(key) {
            edits.replace(self.span(raw)?, value.to_string());
            return Some(());
        }
        let style = self.object_style(object)?;
        let last = self.span(object.members.last()?.1.get())?;
        let member = format!(",{}{}{}{value}", style.member_gap, quoted(key), style.colon);
        edits.insert(last.end, member);
        Some(())
    }

    /// Adds an object after the last item, laid out like the items already there.
    pub fn append(
        self,
        edits: &mut Edits,
        array: &'a str,
        members: &[(&str, Value)],
    ) -> Option<()> {
        let span = self.span(array)?;
        let items = self.array(array).ok()?;
        let Some(last) = items.last() else {
            let style = self.new_style(span.start);
            let item = style.render(members);
            let inside = span.start.checked_add(1)?..span.end.checked_sub(1)?;
            edits.replace(
                inside,
                format!("{}{item}{}", style.item_gap, style.array_close),
            );
            return Some(());
        };
        let last_span = self.span(last)?;
        let item_gap = gap_before(self.text, last_span.start);
        let style = match self.object(last) {
            Ok(object) if !object.members.is_empty() => self.object_style(&object)?,
            _ => self.new_style(span.start),
        };
        edits.insert(
            last_span.end,
            format!(",{item_gap}{}", style.render(members)),
        );
        Some(())
    }

    pub fn remove(self, edits: &mut Edits, array: &'a str, index: usize) -> Option<()> {
        let items = self.array(array).ok()?;
        let item = self.span(items.get(index)?)?;
        let next = items.get(index.checked_add(1)?);
        let before = index.checked_sub(1).and_then(|i| items.get(i));
        let span = match (next, before) {
            (Some(next), _) => item.start..self.span(next)?.start,
            (None, Some(before)) => self.span(before)?.end..item.end,
            (None, None) => {
                let array = self.span(array)?;
                array.start.checked_add(1)?..array.end.checked_sub(1)?
            }
        };
        edits.replace(span, "");
        Some(())
    }

    fn object_style(self, object: &Object<'a>) -> Option<Style> {
        let span = self.span(object.raw)?;
        let first = object.members.first()?;
        let value = self.span(first.1.get())?;
        let inside = self.text.get(span.start.checked_add(1)?..value.start)?;
        let key_at = inside.find('"')?;
        let last = self.span(object.members.last()?.1.get())?;
        Some(Style {
            item_gap: String::new(),
            member_gap: inside.get(..key_at)?.into(),
            colon: inside.get(inside.rfind('"')?.checked_add(1)?..)?.into(),
            object_close: self.text.get(last.end..span.end.checked_sub(1)?)?.into(),
            array_close: String::new(),
        })
    }

    /// The layout for the first item of an array that opens at `at`.
    fn new_style(self, at: usize) -> Style {
        if !self.text.trim_end().contains('\n') {
            return Style {
                colon: ":".into(),
                ..Style::default()
            };
        }
        let (nl, base) = (newline(self.text), indent_at(self.text, at));
        let indents = self.text.lines().map(|l| indent_at(l, 0));
        let unit = indents.into_iter().find(|i| !i.is_empty()).unwrap_or("  ");
        Style {
            item_gap: format!("{nl}{base}{unit}"),
            member_gap: format!("{nl}{base}{unit}{unit}"),
            colon: ": ".into(),
            object_close: format!("{nl}{base}{unit}"),
            array_close: format!("{nl}{base}"),
        }
    }
}

impl<'a> Object<'a> {
    pub fn raw(&self, key: &str) -> Option<&'a str> {
        let found = self.members.iter().find(|(k, _)| k == key)?;
        Some(found.1.get())
    }

    pub fn value(&self, key: &str) -> Option<Value> {
        serde_json::from_str(self.raw(key)?).ok()
    }

    /// A string as it is, and a number or `true` as its text.
    pub fn text(&self, key: &str) -> Option<String> {
        match self.value(key)? {
            Value::String(text) => Some(text),
            Value::Number(number) => Some(number.to_string()),
            Value::Bool(on) => Some(on.to_string()),
            _ => None,
        }
    }
}

#[derive(Default)]
struct Style {
    item_gap: String,
    member_gap: String,
    colon: String,
    object_close: String,
    array_close: String,
}

impl Style {
    fn render(&self, members: &[(&str, Value)]) -> String {
        let members = members
            .iter()
            .map(|(key, value)| format!("{}{}{}{value}", self.member_gap, quoted(key), self.colon));
        let members: Vec<_> = members.collect();
        format!("{{{}{}}}", members.join(","), self.object_close)
    }
}

fn quoted(key: &str) -> String {
    Value::from(key).to_string()
}

/// The whitespace between an item and the `,` or `[` before it.
fn gap_before(text: &str, at: usize) -> &str {
    let before = text.get(..at).unwrap_or_default();
    let kept = before.trim_end_matches([' ', '\t', '\r', '\n']).len();
    before.get(kept..).unwrap_or_default()
}

#[cfg(test)]
#[path = "json_tests.rs"]
mod tests;
