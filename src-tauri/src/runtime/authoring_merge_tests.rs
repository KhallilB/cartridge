use std::collections::BTreeMap;

use super::*;
use crate::sdk::{EntityRecord, EntitySchema, EntitySummary, ProfileMatch, RomHeader, StagedEdit};

const BROKEN: u8 = 0xFF;

/// Lamps in a list: a count, then one byte each. An id is a place in the list.
struct Lamps;

impl GameAdapter for Lamps {
    fn match_rom(&self, _: &RomHeader, _: &[u8]) -> ProfileMatch {
        ProfileMatch::DowngradedToLayer1 {
            reason: "only for merging".into(),
        }
    }

    fn schemas(&self) -> &[EntitySchema] {
        &[]
    }

    fn list_entities(&self, _: &[u8], _: &str) -> Result<Vec<EntitySummary>, AdapterError> {
        Ok(Vec::new())
    }

    fn read_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        let at: usize = id.as_str().parse().expect("a place");
        if at >= usize::from(rom[0]) {
            return Err(AdapterError::UnknownEntity {
                schema_id: schema_id.into(),
                id: id.clone(),
            });
        }
        if rom[at + 1] == BROKEN {
            return Err(AdapterError::CodecError("a broken lamp".into()));
        }
        Ok(EntityRecord {
            schema_id: schema_id.into(),
            id: id.clone(),
            fields: glow(rom[at + 1]),
        })
    }

    fn stage_edit(&self, _: &[u8], _: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        Ok(Vec::new())
    }

    fn id_after_delete(
        &self,
        (_, gone): (&str, &EntityId),
        (_, id): (&str, &EntityId),
    ) -> Option<EntityId> {
        let [gone, id] = [gone, id].map(|id| id.as_str().parse::<usize>().expect("a place"));
        (gone != id).then(|| (id - usize::from(id > gone)).to_string().into())
    }
}

fn glow(value: u8) -> BTreeMap<String, FieldValue> {
    BTreeMap::from([("glow".into(), FieldValue::U8(value))])
}

fn set(id: &str, value: u8) -> AuthoringMutation {
    AuthoringMutation::Update {
        schema_id: "lamps".into(),
        id: id.into(),
        changes: glow(value),
    }
}

fn delete(id: &str) -> AuthoringMutation {
    AuthoringMutation::Delete {
        schema_id: "lamps".into(),
        id: id.into(),
    }
}

/// A bundle under way in a game with three lamps.
struct Bundle {
    game: Vec<u8>,
    writes: Writes,
}

const BEFORE: [u8; 5] = [3, 10, 20, 30, 0];

impl Bundle {
    fn new() -> Self {
        Self {
            game: BEFORE.to_vec(),
            writes: Writes::default(),
        }
    }

    /// Writes the whole list, as an adapter that moves a list does.
    fn write(
        &mut self,
        name: &str,
        list: [u8; 5],
        mutation: Option<&AuthoringMutation>,
        id: &str,
    ) -> Result<(), String> {
        let patches = vec![BytePatch {
            offset: 0,
            bytes: list.to_vec(),
        }];
        self.writes
            .check(&Lamps, &list, &patches, mutation)
            .map_err(|clash| match clash {
                Clash::SameBytes => "same bytes".to_owned(),
                Clash::Undoes(earlier) => format!("undoes {earlier}"),
            })?;
        self.writes.add(&Lamps, &list, name, patches, mutation, id);
        self.game = list.to_vec();
        Ok(())
    }

    fn now(&self, id: &str) -> Option<String> {
        let now = self.writes.current_id(&Lamps, "lamps", &id.into());
        now.map(|id| id.0)
    }
}

#[test]
fn records_share_a_list_while_each_keeps_what_it_asked_for() {
    let mut bundle = Bundle::new();
    let first = bundle.write("first", [3, 11, 20, 30, 0], Some(&set("0", 11)), "0");
    assert_eq!(first, Ok(()));
    let undone = bundle.write("late", [3, 10, 21, 30, 0], Some(&set("1", 21)), "1");
    assert_eq!(undone, Err("undoes first".into()));
    let kept = bundle.write("second", [3, 11, 21, 30, 0], Some(&set("1", 21)), "1");
    assert_eq!(kept, Ok(()));
}

#[test]
fn a_delete_moves_the_ids_after_it() {
    let mut bundle = Bundle::new();
    let last = bundle.write("last", [3, 10, 20, 33, 0], Some(&set("2", 33)), "2");
    assert_eq!(last, Ok(()));
    let gone = bundle.write("gone", [2, 20, 33, 0, 0], Some(&delete("0")), "0");
    assert_eq!(gone, Ok(()));
    let now = ["0", "1", "2"].map(|id| bundle.now(id));
    assert_eq!(now, [None, Some("0".into()), Some("1".into())]);
    // What was asked for "last" is looked for where it is now.
    let undone = bundle.write("late", [2, 21, 30, 0, 0], Some(&set("0", 21)), "0");
    assert_eq!(undone, Err("undoes last".into()));
    let deleted = bundle.write("again", [1, 20, 0, 0, 0], Some(&delete("1")), "1");
    assert_eq!(deleted, Err("undoes last".into()));
}

#[test]
fn bytes_without_a_record_are_never_written_twice() {
    let mut bundle = Bundle::new();
    assert_eq!(bundle.write("picture", BEFORE, None, ""), Ok(()));
    let over = bundle.write("lamp", [3, 11, 20, 30, 0], Some(&set("0", 11)), "0");
    assert_eq!(over, Err("same bytes".into()));
}

#[test]
fn only_what_is_different_at_the_end_is_kept() {
    let mut bundle = Bundle::new();
    let added = [4, 10, 20, 30, 40];
    assert_eq!(
        bundle.write("off", [2, 10, 20, 0, 0], Some(&delete("2")), "2"),
        Ok(())
    );
    assert_eq!(
        bundle.write("back", BEFORE, Some(&set("2", 30)), "2"),
        Ok(())
    );
    assert_eq!(bundle.writes.merged(&BEFORE, &bundle.game), []);
    assert_eq!(
        bundle.write("more", added, Some(&set("3", 40)), "3"),
        Ok(())
    );
    let merged = bundle.writes.merged(&BEFORE, &bundle.game);
    let whole = BytePatch {
        offset: 0,
        bytes: added.to_vec(),
    };
    assert_eq!(merged, [whole]);
}

#[test]
fn writes_that_only_touch_are_fine_but_one_never_writes_a_byte_twice() {
    let mut bundle = Bundle::new();
    assert_eq!(bundle.write("picture", BEFORE, None, ""), Ok(()));
    let patch = |offset| BytePatch {
        offset,
        bytes: vec![1, 2],
    };
    let check = |patches: &[BytePatch]| bundle.writes.check(&Lamps, &BEFORE, patches, None);
    assert!(check(&[patch(5), patch(7)]).is_ok());
    assert!(matches!(check(&[patch(4)]), Err(Clash::SameBytes)));
    let twice = check(&[patch(5), patch(6)]);
    assert!(matches!(twice, Err(Clash::SameBytes)));
}

#[test]
fn a_short_write_inside_a_longer_one_loses_nothing() {
    let mut bundle = Bundle::new();
    let after = [3, 11, 20, 30, 7];
    let long = bundle.write("long", after, Some(&set("0", 11)), "0");
    assert_eq!(long, Ok(()));
    let inside = vec![BytePatch {
        offset: 1,
        bytes: vec![11],
    }];
    let again = set("0", 11);
    let writes = &mut bundle.writes;
    writes.add(&Lamps, &after, "short", inside, Some(&again), "0");
    let whole = BytePatch {
        offset: 0,
        bytes: after.to_vec(),
    };
    assert_eq!(writes.merged(&BEFORE, &after), [whole]);
}

#[test]
fn a_record_that_cant_be_read_is_there_but_shares_nothing() {
    let broken = [3, BROKEN, 20, 30, 0];
    let there = |id: &str| was_there(&Lamps, &broken, "lamps", &id.into());
    assert_eq!(there("0"), Ok(()));
    assert!(matches!(
        there("3"),
        Err(AdapterError::UnknownEntity { .. })
    ));

    let mut bundle = Bundle::new();
    let first = bundle.write("broken", broken, Some(&set("0", BROKEN)), "0");
    assert_eq!(first, Ok(()));
    let list = [3, BROKEN, 21, 30, 0];
    let over = bundle.write("late", list, Some(&set("1", 21)), "1");
    assert_eq!(over, Err("same bytes".into()));
}
