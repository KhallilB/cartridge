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

/// Names by list id, then value: the plain name and the disambiguated name to show.
type ListedNames = BTreeMap<String, BTreeMap<u32, (String, String)>>;

/// Gives the names in records the same numbers as their lists. Reads each list once.
pub(super) struct RecordNames<'a> {
    adapter: &'a dyn GameAdapter,
    rom: &'a [u8],
    lists: ListedNames,
}

impl<'a> RecordNames<'a> {
    pub(super) fn new(adapter: &'a dyn GameAdapter, rom: &'a [u8]) -> Self {
        Self {
            adapter,
            rom,
            lists: ListedNames::new(),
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
            let Some(field_val) = view.record.fields.get(&field.name) else {
                continue;
            };
            let replacement = match field_val {
                FieldValue::List(items) => {
                    self.ensure_list(list);
                    self.lists
                        .get(list)
                        .and_then(|entries| disambiguate_list(items, name, entries))
                }
                scalar => {
                    let Some(value) = whole_number(scalar) else {
                        continue;
                    };
                    self.ensure_list(list);
                    self.lists
                        .get(list)
                        .and_then(|entries| entries.get(&value))
                        .filter(|(plain, shown)| plain != shown && plain == name)
                        .map(|(plain, shown)| (plain.clone(), shown.clone()))
                }
            };
            // A name only this record gives the value stays as it is.
            if let Some((plain, shown)) = replacement {
                name.clone_from(&shown);
                let pieces = view.outcome.iter_mut();
                for piece in pieces.flat_map(|o| iter::once(&mut o.main).chain(&mut o.members)) {
                    rename(piece, &field.name, &plain, &shown);
                }
            }
        }
        view
    }

    fn ensure_list(&mut self, list: &str) {
        if !self.lists.contains_key(list) {
            let entries = self.read_list(list);
            self.lists.insert(list.to_owned(), entries);
        }
    }

    /// Nothing for a list that can't be read, so its records still open.
    fn read_list(&self, list: &str) -> BTreeMap<u32, (String, String)> {
        let plain = self.adapter.name_list(self.rom, list).unwrap_or_default();
        let shown = tell_apart(plain.clone());
        plain
            .into_iter()
            .zip(shown)
            .map(|(plain, shown)| (plain.value, (plain.name, shown.name)))
            .collect()
    }
}

fn disambiguate_list(
    items: &[FieldValue],
    current: &str,
    entries: &BTreeMap<u32, (String, String)>,
) -> Option<(String, String)> {
    let pairs: Vec<(&str, &str)> = items
        .iter()
        .filter_map(|item| {
            let (plain, shown) = entries.get(&whole_number(item)?)?;
            Some((plain.as_str(), shown.as_str()))
        })
        .collect();
    let plain_joined = pairs
        .iter()
        .map(|(plain, _)| *plain)
        .collect::<Vec<_>>()
        .join(", ");
    if !plain_joined.is_empty() && current == plain_joined {
        let shown_joined = pairs
            .iter()
            .map(|(_, shown)| *shown)
            .collect::<Vec<_>>()
            .join(", ");
        return (shown_joined != current).then_some((plain_joined, shown_joined));
    }
    let parts: Vec<&str> = current.split(", ").collect();
    if parts.len() != items.len() {
        return None;
    }
    let mut changed = false;
    let mut rebuilt = Vec::with_capacity(parts.len());
    for (part, item) in parts.into_iter().zip(items) {
        let renamed = whole_number(item)
            .and_then(|v| entries.get(&v))
            .filter(|(plain, shown)| plain != shown && plain == part)
            .map(|(_, shown)| shown.as_str());
        if let Some(shown) = renamed {
            changed = true;
            rebuilt.push(shown);
        } else {
            rebuilt.push(part);
        }
    }
    changed.then(|| (current.to_owned(), rebuilt.join(", ")))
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
        FieldValue::I32(v) => v.try_into().ok(),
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
            detail: None,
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

    #[test]
    fn runtime_names_resolves_and_disambiguates_i32_and_named_list_fields() {
        use crate::sdk::{
            BytePatch, EntityId, EntityRecord, EntitySummary, FieldConstraints, FieldDescriptor,
            FieldDisplay, FieldType, ListFieldSpec, ProfileMatch, RomHeader, StagedEdit,
        };

        struct StubAdapter {
            schemas: Vec<EntitySchema>,
        }

        impl GameAdapter for StubAdapter {
            fn match_rom(&self, _: &RomHeader, _: &[u8]) -> ProfileMatch {
                unreachable!()
            }
            fn schemas(&self) -> &[EntitySchema] {
                &self.schemas
            }
            fn list_entities(&self, _: &[u8], _: &str) -> Result<Vec<EntitySummary>, AdapterError> {
                unreachable!()
            }
            fn read_entity(
                &self,
                _: &[u8],
                _: &str,
                _: &EntityId,
            ) -> Result<EntityRecord, AdapterError> {
                unreachable!()
            }
            fn stage_edit(&self, _: &[u8], _: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
                unreachable!()
            }
            fn name_list(&self, _: &[u8], list: &str) -> Result<Vec<NameEntry>, AdapterError> {
                let rows: &[(u32, &str)] = match list {
                    "roles" => &[(1, "Pilot"), (2, "Gunner"), (3, "Pilot")],
                    "skills" => &[(1, "Strike"), (2, "Guard"), (3, "Strike")],
                    _ => return Err(AdapterError::UnknownNameList(list.into())),
                };
                Ok(rows
                    .iter()
                    .map(|&(value, name)| NameEntry {
                        value,
                        name: name.into(),
                        detail: None,
                    })
                    .collect())
            }
        }

        let adapter = StubAdapter {
            schemas: vec![EntitySchema {
                id: "crew".into(),
                label: "Crew".into(),
                fields: vec![
                    FieldDescriptor {
                        name: "role".into(),
                        label: "Role".into(),
                        field_type: FieldType::I32,
                        constraints: FieldConstraints::default(),
                        display: FieldDisplay {
                            names: Some("roles".into()),
                            ..FieldDisplay::default()
                        },
                    },
                    FieldDescriptor {
                        name: "neg_role".into(),
                        label: "Negative Role".into(),
                        field_type: FieldType::I32,
                        constraints: FieldConstraints::default(),
                        display: FieldDisplay {
                            names: Some("roles".into()),
                            ..FieldDisplay::default()
                        },
                    },
                    FieldDescriptor {
                        name: "skills".into(),
                        label: "Skills".into(),
                        field_type: FieldType::List(ListFieldSpec {
                            item_type: Box::new(FieldType::U16),
                            item_constraints: FieldConstraints::default(),
                            min_len: 1,
                            max_len: 4,
                            empty_value: Some(Box::new(FieldValue::U16(0))),
                            gapless: true,
                            unique: false,
                        }),
                        constraints: FieldConstraints::default(),
                        display: FieldDisplay {
                            names: Some("skills".into()),
                            ..FieldDisplay::default()
                        },
                    },
                ],
                operations: Vec::new(),
                creation_template: None,
                members: None,
            }],
        };

        let view = RecordView {
            record: EntityRecord {
                schema_id: "crew".into(),
                id: "0".into(),
                fields: BTreeMap::from([
                    ("role".into(), FieldValue::I32(3)),
                    ("neg_role".into(), FieldValue::I32(-1)),
                    (
                        "skills".into(),
                        FieldValue::List(vec![
                            FieldValue::U16(1),
                            FieldValue::U16(2),
                            FieldValue::U16(3),
                        ]),
                    ),
                ]),
            },
            names: BTreeMap::from([
                ("role".into(), "Pilot".into()),
                ("neg_role".into(), "Custom".into()),
                ("skills".into(), "Strike, Guard, Strike".into()),
            ]),
            limits: BTreeMap::new(),
            outcome: None,
            shared: None,
            availability: BTreeMap::new(),
            derived: Vec::new(),
            member_capabilities: None,
        };

        let disambiguated = RecordNames::new(&adapter, &[]).tell_apart(view);
        assert_eq!(
            disambiguated.names.get("role").map(String::as_str),
            Some("Pilot (3)")
        );
        assert_eq!(
            disambiguated.names.get("neg_role").map(String::as_str),
            Some("Custom")
        );
        assert_eq!(
            disambiguated.names.get("skills").map(String::as_str),
            Some("Strike (1), Guard, Strike (3)")
        );
    }
}
