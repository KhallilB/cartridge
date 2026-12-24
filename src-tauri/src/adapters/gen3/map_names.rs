//! What maps and the people on them are called.

use std::collections::BTreeMap;

use crate::adapters::gen3::events::FixedBattle;
use crate::adapters::gen3::map::{area_id, MapTableConfig};
use crate::adapters::gen3::names::{NameListConfig, NameReader};
use crate::adapters::gen3_engine::{record_name, record_span, TableDescriptor};

/// Names for every map and trainer. Open it once per call: it reads all of them.
pub(crate) struct MapNames {
    /// By bank and index. A map whose area can't be read is missing.
    maps: BTreeMap<(usize, usize), String>,
    trainers: Vec<Option<String>>,
}

impl MapNames {
    pub(crate) fn open(
        rom: &[u8],
        maps: &MapTableConfig,
        lists: &BTreeMap<String, NameListConfig>,
        trainers: Option<&TableDescriptor>,
    ) -> Self {
        let list = maps.area_names.as_ref().and_then(|list| lists.get(list));
        let areas = list.and_then(|list| NameReader::open(rom, list).ok());
        let area_name = |(bank, index)| {
            let id = area_id(rom, maps, bank, index)?;
            areas?.shown(id.into()).filter(|n| !n.trim().is_empty())
        };
        let mut names = BTreeMap::new();
        let mut uses: BTreeMap<String, usize> = BTreeMap::new();
        for place in maps.places() {
            if let Some(name) = area_name(place) {
                *uses.entry(name.clone()).or_default() += 1;
                names.insert(place, name);
            }
        }
        for ((bank, index), name) in &mut names {
            if uses.get(name).is_some_and(|&maps| maps > 1) {
                *name = format!("{name} ({bank}:{index})");
            }
        }
        let name_of = |table: &TableDescriptor, trainer| {
            let (start, end) = record_span(rom.len(), table, "", trainer).ok()?;
            record_name(rom.get(start..end)?, table, rom.len(), start).ok()?
        };
        let trainers = trainers.map_or_else(Vec::new, |table| {
            (0..table.count).map(|id| name_of(table, id)).collect()
        });
        Self {
            maps: names,
            trainers,
        }
    }

    pub(crate) fn map_name(&self, bank: usize, index: usize) -> String {
        let name = self.maps.get(&(bank, index)).cloned();
        name.unwrap_or_else(|| format!("Map {bank}:{index}"))
    }

    /// Enough on one map, where numbers don't repeat.
    pub(super) fn person_name(&self, local_id: u8, battle: Option<&FixedBattle>) -> String {
        let trainer = battle.and_then(|b| self.trainers.get(usize::from(b.trainer))?.clone());
        trainer.unwrap_or_else(|| format!("Person {local_id}"))
    }

    /// For lists that cover every map.
    pub(super) fn person_on_map(
        &self,
        (bank, index): (usize, usize),
        local_id: u8,
        battle: Option<&FixedBattle>,
    ) -> String {
        let person = self.person_name(local_id, battle);
        format!("{person}, {}", self.map_name(bank, index))
    }
}

#[cfg(test)]
#[path = "map_names_test.rs"]
pub(super) mod tests;
