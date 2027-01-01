//! Edits JSON in place. serde_json finds every span, so there is no second JSON parser to trust.

use std::fmt;
use std::ops::Range;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use serde_json::Value;

use super::edit::Edits;
use super::problem::{problem, Details};
use crate::sdk::WorkspaceResult;

/// An object's members in file order.
pub(super) struct Object<'a> {
    raw: &'a str,
    members: Vec<(String, &'a RawValue)>,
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

    fn object_style(self, object: &Object<'a>) -> Option<Style> {
        let span = self.span(object.raw)?;
        let first = object.members.first()?;
        let value = self.span(first.1.get())?;
        let inside = self.text.get(span.start.checked_add(1)?..value.start)?;
        let key_at = inside.find('"')?;
        Some(Style {
            member_gap: inside.get(..key_at)?.into(),
            colon: inside.get(inside.rfind('"')?.checked_add(1)?..)?.into(),
        })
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

struct Style {
    member_gap: String,
    colon: String,
}

fn quoted(key: &str) -> String {
    Value::from(key).to_string()
}

#[cfg(test)]
#[path = "json_tests.rs"]
mod tests;
