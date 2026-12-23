use std::collections::BTreeMap;

use crate::adapters::gen3::names::{NameListConfig, NameReader};
use crate::adapters::gen3_engine::PartyLayout;
use crate::sdk::{EntityRecord, FieldDescriptor, FieldLimit, FieldValue};

/// The open name list behind each named field of one schema.
pub(crate) struct FieldNames<'a>(Vec<(&'a str, NameReader<'a>)>);

impl<'a> FieldNames<'a> {
    /// A list that fails its check is left out, so its fields keep only their numbers.
    pub(crate) fn open(
        rom: &'a [u8],
        lists: &'a BTreeMap<String, NameListConfig>,
        fields: &'a [FieldDescriptor],
    ) -> Self {
        let mut opened: BTreeMap<&str, Option<NameReader<'a>>> = BTreeMap::new();
        let named = fields.iter().filter_map(|field| {
            let list = field.display.names.as_deref()?;
            let names = *opened
                .entry(list)
                .or_insert_with(|| NameReader::open(rom, lists.get(list)?).ok());
            Some((field.name.as_str(), names?))
        });
        Self(named.collect())
    }

    pub(crate) fn of(&self, record: &EntityRecord) -> BTreeMap<String, String> {
        self.0
            .iter()
            .filter_map(|(field, names)| {
                let value = match *record.fields.get(*field)? {
                    FieldValue::U8(v) => u32::from(v),
                    FieldValue::U16(v) => u32::from(v),
                    FieldValue::U32(v) => v,
                    _ => return None,
                };
                Some(((*field).to_owned(), names.shown(value)?))
            })
            .collect()
    }
}

/// Growing a party means moving it, which edits can't do. A full party has only the schema's limit.
pub(crate) fn party_limits(
    party: &PartyLayout,
    record: &EntityRecord,
) -> BTreeMap<String, FieldLimit> {
    let Some(&FieldValue::U8(size)) = record.fields.get(&party.size_field) else {
        return BTreeMap::new();
    };
    if size >= party.max_party_size {
        return BTreeMap::new();
    }
    let limit = FieldLimit {
        min: Some(u64::from(size.min(1))),
        max: Some(u64::from(size)),
        reason: Some(match size {
            0 => "No party".into(),
            1 => "1 of 1, can't grow yet".into(),
            _ => format!("Can't grow past {size} yet"),
        }),
    };
    BTreeMap::from([(party.size_field.clone(), limit)])
}

#[cfg(test)]
mod tests {
    use crate::adapters::gen3_engine::tests::synthetic_emerald_fixture;
    use crate::adapters::gen3_engine::Gen3Adapter;
    use crate::sdk::{EntityId, FieldLimit, GameAdapter, RecordView};

    fn view(adapter: &Gen3Adapter, rom: &[u8], id: &str) -> RecordView {
        adapter
            .view_entity(rom, "trainers", &EntityId::from(id))
            .expect("view")
    }

    fn limit(min: u64, max: u64, reason: &str) -> Option<FieldLimit> {
        Some(FieldLimit {
            min: Some(min),
            max: Some(max),
            reason: Some(reason.into()),
        })
    }

    #[test]
    fn a_party_cannot_exceed_its_own_size() {
        let (mut rom, adapter) = synthetic_emerald_fixture();
        let size = |rom: &[u8], id: &str| view(&adapter, rom, id).limits.get("party_size").cloned();
        assert_eq!(size(&rom, "2"), limit(1, 1, "1 of 1, can't grow yet"));
        assert_eq!(size(&rom, "1"), limit(1, 2, "Can't grow past 2 yet"));

        // Six is all the table allows, so this record adds nothing to the schema.
        rom[0x0400 + 40 + 32] = 6;
        assert!(view(&adapter, &rom, "1").limits.is_empty());
    }

    #[test]
    fn an_empty_party_has_no_size_limit_to_break() {
        let (rom, adapter) = synthetic_emerald_fixture();
        let limits = view(&adapter, &rom, "0").limits;
        assert_eq!(limits.get("party_size").cloned(), limit(0, 0, "No party"));
    }

    #[test]
    fn party_members_are_named_when_their_list_has_them() {
        let (mut rom, adapter) = synthetic_emerald_fixture();
        rom[0x0800 + 4..0x0800 + 6].copy_from_slice(&1u16.to_le_bytes());
        let names = view(&adapter, &rom, "1").names;
        assert_eq!(
            names.get("party_0_species").map(String::as_str),
            Some("Emberfox")
        );
        assert_eq!(names.get("party_1_species"), None);
    }
}
