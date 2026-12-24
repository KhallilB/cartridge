//! The names people and agents choose from. Names that repeat get their numbers here, for every game.

use std::collections::{BTreeMap, BTreeSet};
use std::iter;

use crate::sdk::{
    AdapterError, EntitySchema, FieldValue, GameAdapter, NameEntry, OutcomePiece, RecordView,
};

/// A list with its number after each name that repeats, as in "Scout (2)".
pub(super) fn name_list(
    adapter: &dyn GameAdapter,
    rom: &[u8],
    list: &str,
) -> Result<Vec<NameEntry>, AdapterError> {
    adapter.name_list(rom, list).map(tell_apart)
}

fn tell_apart(mut names: Vec<NameEntry>) -> Vec<NameEntry> {
    loop {
        let mut seen = BTreeSet::new();
        let repeated: BTreeSet<String> = names
            .iter()
            .filter(|entry| !seen.insert(&entry.name))
            .map(|entry| entry.name.clone())
            .collect();
        let mut added = false;
        for entry in &mut names {
            let number = format!(" ({})", entry.value);
            if repeated.contains(&entry.name) && !entry.name.ends_with(&number) {
                entry.name.push_str(&number);
                added = true;
            }
        }
        // A number can make a name equal to one the game already has.
        if !added {
            return names;
        }
    }
}

/// Numbers that repeat in a list, by list id, then value: the plain name and the one to show.
type Repeated = BTreeMap<String, BTreeMap<u32, (String, String)>>;

/// Gives the names in records the same numbers as their lists. Reads each list once.
pub(super) struct RecordNames<'a> {
    adapter: &'a dyn GameAdapter,
    rom: &'a [u8],
    repeated: Repeated,
}

impl<'a> RecordNames<'a> {
    pub(super) fn new(adapter: &'a dyn GameAdapter, rom: &'a [u8]) -> Self {
        Self {
            adapter,
            rom,
            repeated: Repeated::new(),
        }
    }

    pub(super) fn tell_apart(&mut self, mut view: RecordView) -> RecordView {
        let schemas: &[EntitySchema] = self.adapter.schemas();
        let schema = schemas.iter().find(|s| s.id == view.record.schema_id);
        for field in schema.into_iter().flat_map(|schema| &schema.fields) {
            let (Some(list), Some(name)) = (&field.display.names, view.names.get_mut(&field.name))
            else {
                continue;
            };
            let Some(value) = view.record.fields.get(&field.name).and_then(whole_number) else {
                continue;
            };
            if !self.repeated.contains_key(list) {
                let repeated = self.read_repeated(list);
                self.repeated.insert(list.clone(), repeated);
            }
            let listed = self.repeated.get(list).and_then(|names| names.get(&value));
            // A name only this record gives the value stays as it is.
            if let Some((plain, shown)) = listed.filter(|(plain, _)| plain == name) {
                name.clone_from(shown);
                let pieces = view.outcome.iter_mut();
                for piece in pieces.flat_map(|o| iter::once(&mut o.main).chain(&mut o.members)) {
                    rename(piece, &field.name, plain, shown);
                }
            }
        }
        view
    }

    /// Nothing for a list that can't be read, so its records still open.
    fn read_repeated(&self, list: &str) -> BTreeMap<u32, (String, String)> {
        let plain = self.adapter.name_list(self.rom, list).unwrap_or_default();
        let shown = tell_apart(plain.clone());
        let pairs = plain.into_iter().zip(shown);
        pairs
            .filter(|(plain, shown)| plain.name != shown.name)
            .map(|(plain, shown)| (plain.value, (plain.name, shown.name)))
            .collect()
    }
}

/// Two choices with one name would otherwise look the same before and after a change.
fn rename(piece: &mut OutcomePiece, field: &str, plain: &str, shown: &str) {
    let pictures = piece.picture.iter_mut().map(|p| (&p.field, &mut p.label));
    let parts = iter::once(&mut piece.title).chain(&mut piece.details);
    for (opens, text) in pictures.chain(parts.map(|p| (&p.field, &mut p.text))) {
        if opens.as_deref() == Some(field) && text == plain {
            shown.clone_into(text);
        }
    }
}

fn whole_number(value: &FieldValue) -> Option<u32> {
    match *value {
        FieldValue::U8(v) => Some(v.into()),
        FieldValue::U16(v) => Some(v.into()),
        FieldValue::U32(v) => Some(v),
        FieldValue::I8(v) => v.try_into().ok(),
        FieldValue::I16(v) => v.try_into().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(names: &[(u32, &str)]) -> Vec<String> {
        let entry = |&(value, name): &(u32, &str)| NameEntry {
            value,
            name: name.into(),
        };
        let names = tell_apart(names.iter().map(entry).collect());
        names.into_iter().map(|entry| entry.name).collect()
    }

    #[test]
    fn repeated_names_carry_their_number() {
        let names = shown(&[(0, "Scout"), (1, "Guard"), (2, "Scout")]);
        assert_eq!(names, ["Scout (0)", "Guard", "Scout (2)"]);
    }

    #[test]
    fn a_name_that_already_has_its_number_is_left_alone() {
        let names = shown(&[(0, "Scout (0)"), (2, "Scout (2)")]);
        assert_eq!(names, ["Scout (0)", "Scout (2)"]);
        let names = shown(&[(0, "Scout (0)"), (3, "Scout (0)")]);
        assert_eq!(names, ["Scout (0)", "Scout (0) (3)"]);
    }

    #[test]
    fn a_number_never_makes_two_names_equal() {
        let names = shown(&[(4, "Scout"), (5, "Scout"), (6, "Scout (4)")]);
        assert_eq!(names, ["Scout (4)", "Scout (5)", "Scout (4) (6)"]);
    }
}
