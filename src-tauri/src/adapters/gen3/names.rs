use std::collections::BTreeMap;

use serde::Deserialize;

use crate::adapters::gen3::map::u32_at;
use crate::adapters::gen3_engine::{decode_gen3_text, gba_ptr_to_offset, ProfileLoadError};
use crate::sdk::{AdapterError, NameEntry};

const NAME_END: u8 = 0xFF;
/// Text at an address that runs longer than this isn't a name.
const MAX_POINTED_NAME: usize = 32;

/// Names behind a field's numbers: read from the game (`table`) or supplied here (`labels`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameListConfig {
    pub table: Option<NameTable>,
    pub labels: Option<Vec<String>>,
    #[serde(default)]
    pub title_case: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameTable {
    pub offset: usize,
    pub stride: usize,
    pub count: usize,
    /// Where in an entry its text's address is. `None`: the entry is the text.
    pub pointer_at: Option<usize>,
}

impl NameTable {
    /// `None` when the table is empty or runs past `rom_size`.
    fn end(&self, rom_size: usize) -> Option<usize> {
        let len = self.stride.checked_mul(self.count).filter(|&n| n > 0)?;
        self.offset.checked_add(len).filter(|&end| end <= rom_size)
    }

    /// The table's bytes, once its shape is right. Contents are not compared with the original.
    fn checked<'a>(&self, rom: &'a [u8]) -> Result<&'a [u8], AdapterError> {
        let bytes = self
            .end(rom.len())
            .and_then(|end| rom.get(self.offset..end))
            .ok_or(AdapterError::OutOfBounds {
                offset: self.offset,
                len: self.stride.saturating_mul(self.count),
                rom_len: rom.len(),
            })?;
        let mut entries = bytes.chunks_exact(self.stride);
        if self.pointer_at.is_some() {
            // One bad address costs only its own name, so a table is refused when all are bad.
            let readable = |entry| self.text(rom, entry).is_some_and(|text| !text.is_empty());
            return if entries.any(readable) {
                Ok(bytes)
            } else {
                Err(AdapterError::CodecError(
                    "name table has no address of a name".into(),
                ))
            };
        }
        if !entries.all(|name| name.contains(&NAME_END)) {
            return Err(AdapterError::CodecError(
                "name table has a name that never ends".into(),
            ));
        }
        if bytes
            .chunks_exact(self.stride)
            .all(|name| name.first() == Some(&NAME_END))
        {
            return Err(AdapterError::CodecError("name table is empty".into()));
        }
        Ok(bytes)
    }

    /// The bytes of one entry's name. `None` when its address leads nowhere or to endless text.
    fn text<'a>(&self, rom: &'a [u8], entry: &'a [u8]) -> Option<&'a [u8]> {
        let Some(at) = self.pointer_at else {
            return Some(entry);
        };
        let start = gba_ptr_to_offset(u32_at(entry, at).ok()?, rom.len()).ok()?;
        let text = rom.get(start..)?;
        let mut letters = text.iter().take(MAX_POINTED_NAME);
        text.get(..letters.position(|&b| b == NAME_END)?)
    }

    fn pointer_fits(&self) -> bool {
        let end = self.pointer_at.map_or(Some(0), |at| at.checked_add(4));
        end.is_some_and(|end| end <= self.stride)
    }
}

/// Rejects mistakes in the profile itself. A ROM's table is checked only when it is read.
pub(crate) fn validate_name_lists(
    lists: &BTreeMap<String, NameListConfig>,
    rom_size: usize,
) -> Result<(), ProfileLoadError> {
    for (id, list) in lists {
        match (&list.table, &list.labels) {
            (Some(table), None) if table.end(rom_size).is_none() => {
                return Err(ProfileLoadError(format!(
                    "name list '{id}' table is empty or exceeds rom_size {rom_size}"
                )));
            }
            (Some(table), None) if !table.pointer_fits() => {
                return Err(ProfileLoadError(format!(
                    "name list '{id}' pointer_at doesn't leave 4 bytes in each entry"
                )));
            }
            (Some(_), None) | (None, Some(_)) => {}
            _ => {
                return Err(ProfileLoadError(format!(
                    "name list '{id}' needs a table or labels, and not both"
                )));
            }
        }
    }
    Ok(())
}

/// A list ready to look names up in. Opening it checks a table's shape once for every lookup.
#[derive(Clone, Copy)]
pub(crate) struct NameReader<'a> {
    source: NameSource<'a>,
    title_case: bool,
}

#[derive(Clone, Copy)]
enum NameSource<'a> {
    Table {
        rom: &'a [u8],
        bytes: &'a [u8],
        table: &'a NameTable,
    },
    Labels(&'a [String]),
}

impl<'a> NameReader<'a> {
    pub(crate) fn open(rom: &'a [u8], cfg: &'a NameListConfig) -> Result<Self, AdapterError> {
        let source = match &cfg.table {
            Some(table) => NameSource::Table {
                rom,
                bytes: table.checked(rom)?,
                table,
            },
            None => NameSource::Labels(cfg.labels.as_deref().unwrap_or_default()),
        };
        Ok(Self {
            source,
            title_case: cfg.title_case,
        })
    }

    /// The name as stored. `None` when it is missing or unreadable.
    pub(crate) fn raw(&self, value: u32) -> Option<String> {
        let index = usize::try_from(value).ok()?;
        let name = match self.source {
            NameSource::Table { rom, bytes, table } => {
                let entry = bytes.chunks_exact(table.stride).nth(index)?;
                decode_name(table.text(rom, entry)?)?
            }
            NameSource::Labels(labels) => labels.get(index)?.clone(),
        };
        (!name.is_empty()).then_some(name)
    }

    /// The name for screens and agents, in title case when the profile asks for it.
    pub(crate) fn shown(&self, value: u32) -> Option<String> {
        let name = self.raw(value)?;
        Some(if self.title_case {
            title_case(&name)
        } else {
            name
        })
    }

    /// Raw bytes of one table entry (up to stride or terminator), or `None` for label lists.
    pub(crate) fn raw_entry_bytes(&self, value: u32) -> Option<&'a [u8]> {
        let index = usize::try_from(value).ok()?;
        match self.source {
            NameSource::Table { rom, bytes, table } => {
                let entry = bytes.chunks_exact(table.stride).nth(index)?;
                table.text(rom, entry)
            }
            NameSource::Labels(_) => None,
        }
    }

    pub(crate) fn count(&self) -> usize {
        match self.source {
            NameSource::Table { table, .. } => table.count,
            NameSource::Labels(labels) => labels.len(),
        }
    }
}

/// Every readable name.
pub(crate) fn list_names(rom: &[u8], cfg: &NameListConfig) -> Result<Vec<NameEntry>, AdapterError> {
    let names = NameReader::open(rom, cfg)?;
    let entries = (0..u32::try_from(names.count()).unwrap_or(u32::MAX))
        .filter_map(|value| {
            names.shown(value).map(|name| NameEntry {
                value,
                name,
                detail: None,
            })
        })
        .collect();
    Ok(entries)
}

/// Unlike `decode_gen3_text`, one unknown letter makes the whole name unknown.
fn decode_name(bytes: &[u8]) -> Option<String> {
    let mut name = String::new();
    for &byte in bytes.iter().take_while(|&&b| b != NAME_END) {
        match byte {
            0x1B => name.push('é'),
            0x53 => name.push_str("PK"),
            0x54 => name.push_str("MN"),
            0xB5 => name.push('♂'),
            0xB6 => name.push('♀'),
            _ => {
                let letter = decode_gen3_text(&[byte]);
                if letter.is_empty() {
                    return None;
                }
                name.push_str(&letter);
            }
        }
    }
    Some(name)
}

/// The game writes é in lower case even inside a name in capitals, so it doesn't count.
fn title_case(name: &str) -> String {
    if name.chars().any(|c| c.is_lowercase() && c != 'é') {
        return name.to_owned();
    }
    name.split_inclusive([' ', '-', '.'])
        .map(|word| {
            if word.trim_end_matches([' ', '-']) == "PKMN" {
                return word.to_owned();
            }
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| {
                format!("{first}{}", letters.as_str().to_lowercase())
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::adapters::gba_platform::GbaPlatformAdapter;
    use crate::adapters::gen3_engine::tests::synthetic_emerald_fixture;
    use crate::adapters::gen3_engine::{
        encode_gen3_text, Gen3Adapter, Gen3Profile, GBA_ROM_BASE_ADDR,
    };
    use crate::sdk::{
        BaseProvenance, EntityId, FieldValue, GameAdapter, PlatformAdapter, StagedEdit,
    };

    const STRIDE: usize = 13;

    fn raw_name(rom: &[u8], cfg: &NameListConfig, value: u32) -> Option<String> {
        NameReader::open(rom, cfg).ok()?.raw(value)
    }

    fn shown_name(rom: &[u8], cfg: &NameListConfig, value: u32) -> Option<String> {
        NameReader::open(rom, cfg).ok()?.shown(value)
    }

    fn table(offset: usize, stride: usize, count: usize) -> NameListConfig {
        NameListConfig {
            table: Some(NameTable {
                offset,
                stride,
                count,
                pointer_at: None,
            }),
            labels: None,
            title_case: false,
        }
    }

    fn capitals(names: &[&str]) -> NameListConfig {
        NameListConfig {
            table: None,
            labels: Some(names.iter().map(|&n| n.to_owned()).collect()),
            title_case: true,
        }
    }

    /// The fixture with class names written where its profile says they are.
    fn rom_with_classes(names: [&str; 3]) -> (Vec<u8>, Vec<u8>, usize, Gen3Adapter) {
        let (base, adapter) = synthetic_emerald_fixture();
        let start = adapter.profile().name_lists["trainer_classes"]
            .table
            .as_ref()
            .expect("class table")
            .offset;
        let mut rom = base.clone();
        for (i, name) in names.iter().enumerate() {
            let at = start + i * STRIDE;
            rom[at..at + STRIDE].copy_from_slice(&encode_gen3_text(name, STRIDE).expect("encode"));
        }
        (base, rom, start, adapter)
    }

    fn shown(entries: &[NameEntry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn reads_every_letter_or_none_of_the_name() {
        let read = |bytes: &[u8]| raw_name(bytes, &table(0, bytes.len(), 1), 0);

        assert_eq!(
            read(&[0x53, 0x54, 0x00, 0xCE, 0xFF]).as_deref(),
            Some("PKMN T")
        );
        assert_eq!(read(&[0xCD, 0xB5, 0xFF]).as_deref(), Some("S♂"));
        assert_eq!(read(&[0xB6, 0x1B, 0xB4, 0xFF]).as_deref(), Some("♀é’"));
        assert_eq!(read(&[0xC2, 0xF7, 0xFF]), None);
    }

    #[test]
    fn title_case_only_changes_names_in_capitals() {
        for (stored, expected) in [
            ("BLACK BELT", "Black Belt"),
            ("PKMN TRAINER", "PKMN Trainer"),
            ("SWIMMER♂", "Swimmer♂"),
            ("POKéMANIAC", "Pokémaniac"),
            ("McCoy", "McCoy"),
            ("HO-OH", "Ho-Oh"),
            ("S.S. GULL", "S.S. Gull"),
            ("COOK’S HUT", "Cook’s Hut"),
        ] {
            let list = capitals(&[stored]);
            assert_eq!(shown_name(&[], &list, 0).as_deref(), Some(expected));
            assert_eq!(raw_name(&[], &list, 0).as_deref(), Some(stored));
        }
    }

    #[test]
    fn a_table_with_a_name_that_never_ends_is_refused() {
        let (base, mut rom, start, adapter) = rom_with_classes(["SCOUT", "GUARD", "MEDIC"]);
        let class_list = &adapter.profile().name_lists["trainer_classes"];
        assert_eq!(raw_name(&rom, class_list, 0).as_deref(), Some("SCOUT"));

        rom[start + STRIDE..start + 2 * STRIDE].fill(0xBB);
        assert!(adapter.name_list(&rom, "trainer_classes").is_err());
        assert_eq!(raw_name(&rom, class_list, 0), None);

        let platform = GbaPlatformAdapter::new();
        let base_sha = platform.probe_header(&base).expect("probe base").sha256;
        let header = platform.probe_header(&rom).expect("probe");
        let prov = Some(BaseProvenance {
            sha256: &base_sha,
            rom: &base,
        });
        assert!(adapter
            .match_rom_with_base(&header, &rom, prov)
            .is_matched());
        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([("trainer_class".into(), FieldValue::U8(1))]),
        };
        assert!(adapter.stage_edit_with_base(&rom, &edit, prov).is_ok());
    }

    #[test]
    fn a_table_past_the_end_or_with_no_names_is_refused() {
        let (_, rom, _, _) = rom_with_classes(["SCOUT", "GUARD", "MEDIC"]);
        assert!(matches!(
            list_names(&rom, &table(rom.len() - STRIDE, STRIDE, 2)),
            Err(AdapterError::OutOfBounds { .. })
        ));
        assert!(matches!(
            list_names(&[NAME_END; 3 * STRIDE], &table(0, STRIDE, 3)),
            Err(AdapterError::CodecError(_))
        ));
    }

    #[test]
    fn an_unreadable_name_leaves_its_neighbours_with_their_numbers() {
        let (_, mut rom, start, adapter) = rom_with_classes(["SCOUT", "GUARD", "MEDIC"]);
        rom[start + STRIDE] = 0xF7;

        let names = adapter.name_list(&rom, "trainer_classes").expect("list");
        let entry = |value: u32, name: &str| NameEntry {
            value,
            name: name.into(),
            detail: None,
        };
        assert_eq!(names, [entry(0, "Scout"), entry(2, "Medic")]);
    }

    /// Three 8-byte entries, each with its text's address at byte 4.
    fn pointer_table(texts: [&[u8]; 3]) -> (Vec<u8>, NameListConfig) {
        let mut rom = vec![0u8; 0x200];
        for (i, text) in texts.into_iter().enumerate() {
            let at = 0x100 + i * 0x40;
            rom[at..at + text.len()].copy_from_slice(text);
            let address = GBA_ROM_BASE_ADDR + at as u32;
            rom[0xC0 + i * 8 + 4..0xC0 + i * 8 + 8].copy_from_slice(&address.to_le_bytes());
        }
        let mut list = table(0xC0, 8, 3);
        list.table.as_mut().expect("table").pointer_at = Some(4);
        (rom, list)
    }

    #[test]
    fn a_table_of_addresses_loses_only_the_names_it_cannot_read() {
        let (quay, never_ends) = ([0xCB, 0xCF, 0xBB, 0xD3, 0xFF], [0xBB; 0x40]);
        let (mut rom, list) = pointer_table([&quay, &never_ends, &quay]);
        let read = |rom: &[u8]| {
            let names = list_names(rom, &list).expect("list");
            names
                .iter()
                .map(|e| (e.value, e.name.clone()))
                .collect::<Vec<_>>()
        };
        let quay_at = |value| (value, "QUAY".to_owned());
        assert_eq!(read(&rom), [quay_at(0), quay_at(2)]);

        // An address outside the game.
        rom[0xC4..0xC8].copy_from_slice(&0x0200_0000u32.to_le_bytes());
        assert_eq!(read(&rom), [quay_at(2)]);

        rom[0xD4..0xD8].fill(0);
        assert!(list_names(&rom, &list).is_err());
    }

    #[test]
    fn a_renamed_class_shows_its_new_name() {
        let (_, mut rom, start, adapter) = rom_with_classes(["SCOUT", "GUARD", "MEDIC"]);
        let renamed = encode_gen3_text("NIGHT OWL", STRIDE).expect("encode");
        rom[start..start + STRIDE].copy_from_slice(&renamed);

        let names = adapter.name_list(&rom, "trainer_classes").expect("list");
        assert_eq!(shown(&names), ["Night Owl", "Guard", "Medic"]);
    }

    #[test]
    fn a_profile_with_a_wrong_name_list_is_refused() {
        let (_, adapter) = synthetic_emerald_fixture();
        let load = |change: &dyn Fn(&mut Gen3Profile)| {
            let mut profile = adapter.profile().clone();
            change(&mut profile);
            Gen3Adapter::from_profile(profile)
        };
        let set_list = |list: NameListConfig| {
            load(&move |p| {
                p.name_lists.insert("trainer_classes".into(), list.clone());
            })
        };
        assert!(load(&|_| {}).is_ok());

        assert!(load(&|p| {
            let trainers = p.tables.records.get_mut("trainers").expect("trainers");
            trainers.fields[0].names = Some("nope".into());
        })
        .is_err());
        assert!(load(&|p| {
            let trainers = p.tables.records.get_mut("trainers").expect("trainers");
            trainers.members.as_mut().expect("members").fields[0].names = Some("nope".into());
        })
        .is_err());

        assert!(set_list(table(0x0FFF, 2, 1)).is_err());
        assert!(set_list(table(0x0A00, 0, 1)).is_err());
        let addresses_at = |pointer_at: usize| {
            let mut list = table(0x0A00, 8, 3);
            list.table.as_mut().expect("table").pointer_at = Some(pointer_at);
            set_list(list)
        };
        assert!(addresses_at(4).is_ok());
        assert!(addresses_at(5).is_err());
        assert!(addresses_at(usize::MAX).is_err());
        let mut both = table(0x0A00, STRIDE, 3);
        both.labels = Some(vec!["Scout".into()]);
        assert!(set_list(both.clone()).is_err());
        both.table = None;
        both.labels = None;
        assert!(set_list(both).is_err());
    }
}
