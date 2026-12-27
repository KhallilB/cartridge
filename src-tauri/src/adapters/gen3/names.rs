use std::collections::BTreeMap;

use serde::Deserialize;

use crate::adapters::gen3::map::u32_at;
use crate::adapters::gen3_engine::{decode_gen3_text, gba_ptr_to_offset, ProfileLoadError};
use crate::sdk::{AdapterError, NameEntry};

const NAME_END: u8 = 0xFF;
/// Text at an address that runs longer than this isn't a name.
const MAX_POINTED_NAME: usize = 32;

/// Names behind a field's numbers: read from the game (`table`), mapped via `lookup`, or supplied here (`labels`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameListConfig {
    pub table: Option<NameTable>,
    #[serde(default)]
    pub lookup: Option<NameLookupTable>,
    pub labels: Option<Vec<String>>,
    #[serde(default)]
    pub title_case: bool,
    /// Optional display override for entry 0 (e.g., `"None"`).
    #[serde(default)]
    pub zero_name: Option<String>,
    /// Optional concise secondary choice metadata attached to `NameEntry.detail`.
    #[serde(default)]
    pub detail: Option<NameDetailConfig>,
}

/// Indirect ID table mapping `0..count` indices to entries in another name list.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameLookupTable {
    pub offset: usize,
    pub stride: usize,
    pub count: usize,
    /// Byte width of the LE unsigned target ID at byte 0 (1 or 2).
    pub id_length: usize,
    /// Name list id resolving target IDs and optional details.
    pub target_list: String,
}

impl NameLookupTable {
    fn end(&self, rom_size: usize) -> Option<usize> {
        let len = self.stride.checked_mul(self.count).filter(|&n| n > 0)?;
        self.offset.checked_add(len).filter(|&end| end <= rom_size)
    }

    fn read_target_id(&self, entry: &[u8]) -> Option<u32> {
        match self.id_length {
            1 => entry.first().copied().map(u32::from),
            2 => {
                let slice = entry.get(..2)?;
                Some(u32::from(u16::from_le_bytes([
                    *slice.first()?,
                    *slice.get(1)?,
                ])))
            }
            _ => None,
        }
    }

    /// Resolves one 0-based index to its target ID in the ROM, or `None` if out of bounds.
    pub(crate) fn lookup_id(&self, rom: &[u8], index: u32) -> Option<u32> {
        let idx = usize::try_from(index).ok().filter(|&i| i < self.count)?;
        let start = self.offset.checked_add(idx.checked_mul(self.stride)?)?;
        let end = start.checked_add(self.id_length)?;
        self.read_target_id(rom.get(start..end)?)
    }

    fn checked<'a>(&self, rom: &'a [u8], target_count: usize) -> Result<&'a [u8], AdapterError> {
        let bytes = self
            .end(rom.len())
            .and_then(|end| rom.get(self.offset..end))
            .ok_or(AdapterError::OutOfBounds {
                offset: self.offset,
                len: self.stride.saturating_mul(self.count),
                rom_len: rom.len(),
            })?;
        for entry in bytes.chunks_exact(self.stride) {
            let target_id = self.read_target_id(entry).ok_or_else(|| {
                AdapterError::CodecError("lookup name table entry invalid".into())
            })?;
            if usize::try_from(target_id)
                .ok()
                .is_none_or(|id| id >= target_count)
            {
                return Err(AdapterError::CodecError(
                    "lookup name table has an out-of-range id".into(),
                ));
            }
        }
        Ok(bytes)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameTable {
    pub offset: usize,
    pub stride: usize,
    pub count: usize,
    /// Where in an entry its text's address is. `None`: the entry is the text.
    pub pointer_at: Option<usize>,
    /// Byte length of the inline name prefix inside each entry. Defaults to `stride`.
    #[serde(default)]
    pub text_len: Option<usize>,
}

fn default_detail_number_len() -> usize {
    1
}

/// Concise secondary metadata for each choice in a name list.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameDetailConfig {
    pub labels: Option<Vec<String>>,
    pub table: Option<NameDetailTable>,
}

/// ROM table providing secondary choice metadata per entry index.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameDetailTable {
    pub offset: usize,
    pub stride: usize,
    pub count: usize,
    /// Byte offset of a u8 index into `label_list`.
    pub label_offset: Option<usize>,
    /// Name list id resolving `label_offset` values.
    pub label_list: Option<String>,
    /// Byte offset of an unsigned 1- or 2-byte LE number.
    pub number_offset: Option<usize>,
    /// Byte width of the number at `number_offset` (1 or 2).
    #[serde(default = "default_detail_number_len")]
    pub number_length: usize,
    /// Optional text shown when the number is 0 (omitted when `None`).
    pub zero_label: Option<String>,
    /// Optional prefix before non-zero numbers.
    pub number_prefix: Option<String>,
}

impl NameDetailTable {
    fn end(&self, rom_size: usize) -> Option<usize> {
        let len = self.stride.checked_mul(self.count).filter(|&n| n > 0)?;
        self.offset.checked_add(len).filter(|&end| end <= rom_size)
    }
}

impl NameTable {
    fn inline_len(&self) -> usize {
        self.text_len.unwrap_or(self.stride)
    }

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
        let inline_len = self.inline_len();
        if !entries.all(|entry| {
            entry
                .get(..inline_len)
                .is_some_and(|s| s.contains(&NAME_END))
        }) {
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
            return entry.get(..self.inline_len());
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
        let entry_count = match (&list.table, &list.lookup, &list.labels) {
            (Some(table), None, None) if table.end(rom_size).is_none() => {
                return Err(ProfileLoadError(format!(
                    "name list '{id}' table is empty or exceeds rom_size {rom_size}"
                )));
            }
            (Some(table), None, None) if !table.pointer_fits() => {
                return Err(ProfileLoadError(format!(
                    "name list '{id}' pointer_at doesn't leave 4 bytes in each entry"
                )));
            }
            (Some(table), None, None)
                if table
                    .text_len
                    .is_some_and(|n| n == 0 || n > table.stride || table.pointer_at.is_some()) =>
            {
                return Err(ProfileLoadError(format!(
                    "name list '{id}' text_len must be 1..=stride on a direct table"
                )));
            }
            (Some(table), None, None) => table.count,
            (None, Some(lookup), None) => {
                if lookup.end(rom_size).is_none() {
                    return Err(ProfileLoadError(format!(
                        "name list '{id}' lookup table is empty or exceeds rom_size {rom_size}"
                    )));
                }
                if !matches!(lookup.id_length, 1 | 2) || lookup.id_length > lookup.stride {
                    return Err(ProfileLoadError(format!(
                        "name list '{id}' lookup id_length must be 1 or 2 and fit within stride"
                    )));
                }
                let Some(target) = lists.get(&lookup.target_list) else {
                    return Err(ProfileLoadError(format!(
                        "name list '{id}' lookup references unknown target_list '{}'",
                        lookup.target_list
                    )));
                };
                if lookup.target_list == *id || target.lookup.is_some() {
                    return Err(ProfileLoadError(format!(
                        "name list '{id}' lookup cannot chain or self-reference '{}'",
                        lookup.target_list
                    )));
                }
                if list.detail.is_some() {
                    return Err(ProfileLoadError(format!(
                        "name list '{id}' lookup inherits detail from target_list"
                    )));
                }
                lookup.count
            }
            (None, None, Some(labels)) => labels.len(),
            _ => {
                return Err(ProfileLoadError(format!(
                    "name list '{id}' needs exactly one of table, lookup, or labels"
                )));
            }
        };
        if let Some(ref zero) = list.zero_name {
            if zero.trim().is_empty() {
                return Err(ProfileLoadError(format!(
                    "name list '{id}' zero_name must be non-empty"
                )));
            }
        }
        if let Some(ref detail) = list.detail {
            validate_name_detail(id, detail, entry_count, lists, rom_size)?;
        }
    }
    Ok(())
}

fn validate_name_detail(
    id: &str,
    detail: &NameDetailConfig,
    entry_count: usize,
    lists: &BTreeMap<String, NameListConfig>,
    rom_size: usize,
) -> Result<(), ProfileLoadError> {
    match (&detail.table, &detail.labels) {
        (None, Some(labels)) => {
            if labels.len() != entry_count {
                return Err(ProfileLoadError(format!(
                    "name list '{id}' detail labels length {} does not match {entry_count}",
                    labels.len()
                )));
            }
        }
        (Some(dt), None) => {
            if dt.end(rom_size).is_none() {
                return Err(ProfileLoadError(format!(
                    "name list '{id}' detail table is empty or exceeds rom_size {rom_size}"
                )));
            }
            if dt.count != entry_count {
                return Err(ProfileLoadError(format!(
                    "name list '{id}' detail table count {} does not match {entry_count}",
                    dt.count
                )));
            }
            if dt.label_offset.is_none() && dt.number_offset.is_none() {
                return Err(ProfileLoadError(format!(
                    "name list '{id}' detail table needs label_offset or number_offset"
                )));
            }
            match (dt.label_offset, dt.label_list.as_deref()) {
                (Some(off), Some(list_id)) => {
                    if off >= dt.stride {
                        return Err(ProfileLoadError(format!(
                            "name list '{id}' detail label_offset exceeds stride"
                        )));
                    }
                    if list_id == id || !lists.contains_key(list_id) {
                        return Err(ProfileLoadError(format!(
                            "name list '{id}' detail references invalid label_list '{list_id}'"
                        )));
                    }
                }
                (None, None) => {}
                _ => {
                    return Err(ProfileLoadError(format!(
                        "name list '{id}' detail label_offset and label_list must be set together"
                    )));
                }
            }
            if let Some(off) = dt.number_offset {
                if !matches!(dt.number_length, 1 | 2)
                    || off
                        .checked_add(dt.number_length)
                        .is_none_or(|e| e > dt.stride)
                {
                    return Err(ProfileLoadError(format!(
                        "name list '{id}' detail number_offset/number_length invalid"
                    )));
                }
            }
        }
        _ => {
            return Err(ProfileLoadError(format!(
                "name list '{id}' detail needs a table or labels, and not both"
            )));
        }
    }
    Ok(())
}

/// A list ready to look names up in. Opening it checks a table's shape once for every lookup.
#[derive(Clone, Copy)]
pub(crate) struct NameReader<'a> {
    source: NameSource<'a>,
    title_case: bool,
    zero_name: Option<&'a str>,
}

#[derive(Clone, Copy)]
enum DirectSource<'a> {
    Table {
        rom: &'a [u8],
        bytes: &'a [u8],
        table: &'a NameTable,
    },
    Labels(&'a [String]),
}

impl<'a> DirectSource<'a> {
    fn open(rom: &'a [u8], cfg: &'a NameListConfig) -> Result<Self, AdapterError> {
        match &cfg.table {
            Some(table) => Ok(Self::Table {
                rom,
                bytes: table.checked(rom)?,
                table,
            }),
            None if cfg.lookup.is_none() => {
                Ok(Self::Labels(cfg.labels.as_deref().unwrap_or_default()))
            }
            None => Err(AdapterError::CodecError(
                "lookup name list cannot be opened without lists".into(),
            )),
        }
    }

    fn raw(&self, value: u32) -> Option<String> {
        let index = usize::try_from(value).ok()?;
        let name = match *self {
            Self::Table { rom, bytes, table } => {
                let entry = bytes.chunks_exact(table.stride).nth(index)?;
                decode_name(table.text(rom, entry)?)?
            }
            Self::Labels(labels) => labels.get(index)?.clone(),
        };
        (!name.is_empty()).then_some(name)
    }

    fn raw_entry_bytes(&self, value: u32) -> Option<&'a [u8]> {
        let index = usize::try_from(value).ok()?;
        match *self {
            Self::Table { rom, bytes, table } => {
                let entry = bytes.chunks_exact(table.stride).nth(index)?;
                table.text(rom, entry)
            }
            Self::Labels(_) => None,
        }
    }

    fn count(&self) -> usize {
        match *self {
            Self::Table { table, .. } => table.count,
            Self::Labels(labels) => labels.len(),
        }
    }
}

#[derive(Clone, Copy)]
enum NameSource<'a> {
    Direct(DirectSource<'a>),
    Lookup {
        table: &'a NameLookupTable,
        bytes: &'a [u8],
        target: DirectSource<'a>,
        target_title_case: bool,
        target_zero_name: Option<&'a str>,
    },
}

impl<'a> NameReader<'a> {
    pub(crate) fn open(rom: &'a [u8], cfg: &'a NameListConfig) -> Result<Self, AdapterError> {
        if let Some(lookup) = &cfg.lookup {
            return Err(AdapterError::UnknownNameList(lookup.target_list.clone()));
        }
        Ok(Self {
            source: NameSource::Direct(DirectSource::open(rom, cfg)?),
            title_case: cfg.title_case,
            zero_name: cfg.zero_name.as_deref(),
        })
    }

    pub(crate) fn open_in(
        rom: &'a [u8],
        cfg: &'a NameListConfig,
        lists: &'a BTreeMap<String, NameListConfig>,
    ) -> Result<Self, AdapterError> {
        if let Some(lookup) = &cfg.lookup {
            let target_cfg = lists
                .get(&lookup.target_list)
                .ok_or_else(|| AdapterError::UnknownNameList(lookup.target_list.clone()))?;
            let target = DirectSource::open(rom, target_cfg)?;
            let bytes = lookup.checked(rom, target.count())?;
            return Ok(Self {
                source: NameSource::Lookup {
                    table: lookup,
                    bytes,
                    target,
                    target_title_case: target_cfg.title_case,
                    target_zero_name: target_cfg.zero_name.as_deref(),
                },
                title_case: cfg.title_case,
                zero_name: cfg.zero_name.as_deref(),
            });
        }
        Ok(Self {
            source: NameSource::Direct(DirectSource::open(rom, cfg)?),
            title_case: cfg.title_case,
            zero_name: cfg.zero_name.as_deref(),
        })
    }

    fn resolve_target_id(&self, value: u32) -> Option<u32> {
        let index = usize::try_from(value).ok()?;
        match self.source {
            NameSource::Direct(_) => Some(value),
            NameSource::Lookup { table, bytes, .. } => {
                let entry = bytes.chunks_exact(table.stride).nth(index)?;
                table.read_target_id(entry)
            }
        }
    }

    /// The name as stored. `None` when it is missing or unreadable.
    pub(crate) fn raw(&self, value: u32) -> Option<String> {
        match self.source {
            NameSource::Direct(direct) => direct.raw(value),
            NameSource::Lookup {
                table,
                bytes,
                target,
                ..
            } => {
                let index = usize::try_from(value).ok()?;
                let entry = bytes.chunks_exact(table.stride).nth(index)?;
                target.raw(table.read_target_id(entry)?)
            }
        }
    }

    /// The name for screens and agents, in title case when the profile asks for it.
    pub(crate) fn shown(&self, value: u32) -> Option<String> {
        match self.source {
            NameSource::Direct(direct) => {
                if value == 0 {
                    if let Some(zero) = self.zero_name {
                        return Some(zero.to_owned());
                    }
                }
                let name = direct.raw(value)?;
                Some(if self.title_case {
                    title_case(&name)
                } else {
                    name
                })
            }
            NameSource::Lookup {
                table,
                bytes,
                target,
                target_title_case,
                target_zero_name,
            } => {
                let index = usize::try_from(value).ok()?;
                let entry = bytes.chunks_exact(table.stride).nth(index)?;
                let target_id = table.read_target_id(entry)?;
                if target_id == 0 {
                    if let Some(zero) = target_zero_name {
                        return Some(zero.to_owned());
                    }
                }
                let name = target.raw(target_id)?;
                Some(if target_title_case {
                    title_case(&name)
                } else {
                    name
                })
            }
        }
    }

    /// Raw bytes of one table entry (up to stride or terminator), or `None` for label lists.
    pub(crate) fn raw_entry_bytes(&self, value: u32) -> Option<&'a [u8]> {
        match self.source {
            NameSource::Direct(direct) => direct.raw_entry_bytes(value),
            NameSource::Lookup {
                table,
                bytes,
                target,
                ..
            } => {
                let index = usize::try_from(value).ok()?;
                let entry = bytes.chunks_exact(table.stride).nth(index)?;
                target.raw_entry_bytes(table.read_target_id(entry)?)
            }
        }
    }

    pub(crate) fn count(&self) -> usize {
        match self.source {
            NameSource::Direct(direct) => direct.count(),
            NameSource::Lookup { table, .. } => table.count,
        }
    }
}

/// Optional per-entry choice metadata reader. Fails closed to `None` on shape mismatch.
enum DetailReader<'a> {
    Labels(&'a [String]),
    Table {
        bytes: &'a [u8],
        cfg: &'a NameDetailTable,
        labels: Option<NameReader<'a>>,
    },
}

impl<'a> DetailReader<'a> {
    fn open(
        rom: &'a [u8],
        detail: &'a NameDetailConfig,
        lists: &'a BTreeMap<String, NameListConfig>,
    ) -> Option<Self> {
        if let Some(labels) = detail.labels.as_deref() {
            return Some(Self::Labels(labels));
        }
        let cfg = detail.table.as_ref()?;
        let end = cfg.end(rom.len())?;
        let bytes = rom.get(cfg.offset..end)?;
        let labels = match (cfg.label_offset, cfg.label_list.as_deref()) {
            (Some(off), Some(list_id)) => {
                let reader = NameReader::open_in(rom, lists.get(list_id)?, lists).ok()?;
                let limit = reader.count();
                for entry in bytes.chunks_exact(cfg.stride) {
                    let idx = *entry.get(off)?;
                    if usize::from(idx) >= limit {
                        return None;
                    }
                }
                Some(reader)
            }
            _ => None,
        };
        Some(Self::Table { bytes, cfg, labels })
    }

    fn of(&self, value: u32) -> Option<String> {
        let index = usize::try_from(value).ok()?;
        match self {
            Self::Labels(labels) => labels.get(index).filter(|s| !s.trim().is_empty()).cloned(),
            Self::Table { bytes, cfg, labels } => {
                let entry = bytes.chunks_exact(cfg.stride).nth(index)?;
                let label_part = match (cfg.label_offset, labels) {
                    (Some(off), Some(reader)) => {
                        let id = *entry.get(off)?;
                        reader.shown(u32::from(id))
                    }
                    _ => None,
                };
                let number_part = cfg.number_offset.and_then(|off| {
                    let num = match cfg.number_length {
                        1 => u16::from(*entry.get(off)?),
                        2 => {
                            let slice = entry.get(off..off.checked_add(2)?)?;
                            u16::from_le_bytes([*slice.first()?, *slice.get(1)?])
                        }
                        _ => return None,
                    };
                    if num == 0 {
                        cfg.zero_label.clone()
                    } else {
                        Some(match cfg.number_prefix.as_deref() {
                            Some(prefix) => format!("{prefix}{num}"),
                            None => num.to_string(),
                        })
                    }
                });
                match (label_part, number_part) {
                    (Some(label), Some(num)) => Some(format!("{label} · {num}")),
                    (Some(label), None) => Some(label),
                    (None, Some(num)) => Some(num),
                    (None, None) => None,
                }
            }
        }
    }
}

/// Every readable name, with optional choice metadata when its backing table passes shape checks.
pub(crate) fn list_names(
    rom: &[u8],
    cfg: &NameListConfig,
    lists: &BTreeMap<String, NameListConfig>,
) -> Result<Vec<NameEntry>, AdapterError> {
    let names = NameReader::open_in(rom, cfg, lists)?;
    let detail_cfg = cfg.lookup.as_ref().and_then(|l| lists.get(&l.target_list));
    let detail_source = detail_cfg.unwrap_or(cfg);
    let detail = detail_source
        .detail
        .as_ref()
        .and_then(|d| DetailReader::open(rom, d, lists));
    let entries = (0..u32::try_from(names.count()).unwrap_or(u32::MAX))
        .filter_map(|value| {
            let name = names.shown(value)?;
            let target_id = names.resolve_target_id(value)?;
            let entry_detail = if target_id == 0 && detail_source.zero_name.is_some() {
                None
            } else {
                detail.as_ref().and_then(|d| d.of(target_id))
            };
            Some(NameEntry {
                value,
                name,
                detail: entry_detail,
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
                text_len: None,
            }),
            lookup: None,
            labels: None,
            title_case: false,
            zero_name: None,
            detail: None,
        }
    }

    fn capitals(names: &[&str]) -> NameListConfig {
        NameListConfig {
            table: None,
            lookup: None,
            labels: Some(names.iter().map(|&n| n.to_owned()).collect()),
            title_case: true,
            zero_name: None,
            detail: None,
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
        let empty = BTreeMap::new();
        assert!(matches!(
            list_names(&rom, &table(rom.len() - STRIDE, STRIDE, 2), &empty),
            Err(AdapterError::OutOfBounds { .. })
        ));
        assert!(matches!(
            list_names(&[NAME_END; 3 * STRIDE], &table(0, STRIDE, 3), &empty),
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
        let empty = BTreeMap::new();
        let read = |rom: &[u8]| {
            let names = list_names(rom, &list, &empty).expect("list");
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
        assert!(list_names(&rom, &list, &empty).is_err());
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

    #[test]
    fn gen3_move_name_list_populates_concise_detail_and_degrades_when_metadata_fails_shape_check() {
        let mut rom = vec![0u8; 0x1000];
        rom[0xA0..0xB3].copy_from_slice(b"POKEMON EMERBPEE01\x96");
        rom[0xBD] = crate::homebrew_fixture::compute_header_checksum(&rom);

        // Move names at 0x0200 (stride 13, count 4).
        for (i, name) in ["-", "WHOOSH", "JOLT", "WARD"].into_iter().enumerate() {
            let at = 0x0200 + i * 13;
            rom[at..at + 13].copy_from_slice(&encode_gen3_text(name, 13).expect("move"));
        }
        // Type names at 0x0280 (stride 7, count 3).
        for (i, name) in ["WIND", "VOLT", "IRON"].into_iter().enumerate() {
            let at = 0x0280 + i * 7;
            rom[at..at + 7].copy_from_slice(&encode_gen3_text(name, 7).expect("type"));
        }
        // Move metadata table at 0x0300 (stride 12, count 4: power at +1, type at +2).
        for (i, (power, kind)) in [(0u8, 0u8), (40, 0), (65, 1), (0, 2)]
            .into_iter()
            .enumerate()
        {
            let at = 0x0300 + i * 12;
            rom[at + 1] = power;
            rom[at + 2] = kind;
        }
        // Item table at 0x0400 (stride 44, text_len 14, count 3: price u16 at +16, pocket u8 at +26).
        for (i, (name, price, pocket)) in
            [("????????", 0u16, 0u8), ("SALVE", 300, 1), ("SEED", 0, 2)]
                .into_iter()
                .enumerate()
        {
            let at = 0x0400 + i * 44;
            rom[at..at + 14].copy_from_slice(&encode_gen3_text(name, 14).expect("item"));
            rom[at + 16..at + 18].copy_from_slice(&price.to_le_bytes());
            rom[at + 26] = pocket;
        }

        let sha = GbaPlatformAdapter::new()
            .probe_header(&rom)
            .expect("probe")
            .sha256;
        let toml = format!(
            r#"
id = "names-detail-test"
title = "Names Detail Test"
game_code = "BPEE"
base_sha256 = "{sha}"

[signatures]
rom_size = 4096
checks = [{{ name = "code", offset = 0xAC, expected_hex = "42504545" }}]

[tables]

[name_lists.types]
table = {{ offset = 0x0280, stride = 7, count = 3 }}
title_case = true

[name_lists.moves]
table = {{ offset = 0x0200, stride = 13, count = 4 }}
title_case = true
detail = {{ table = {{ offset = 0x0300, stride = 12, count = 4, label_offset = 2, label_list = "types", number_offset = 1, number_length = 1, zero_label = "Status" }} }}

[name_lists.item_pockets]
labels = ["", "Items", "Berries"]

[name_lists.items]
table = {{ offset = 0x0400, stride = 44, count = 3, text_len = 14 }}
title_case = true
zero_name = "None"
detail = {{ table = {{ offset = 0x0400, stride = 44, count = 3, label_offset = 26, label_list = "item_pockets", number_offset = 16, number_length = 2 }} }}

[name_lists.natures]
labels = ["Steady", "Fierce"]
detail = {{ labels = ["Neutral", "+Guard, -Power"] }}
"#
        );
        let adapter = Gen3Adapter::from_toml(&toml).expect("load profile with details");

        let moves = adapter.name_list(&rom, "moves").expect("moves");
        assert_eq!(
            moves,
            vec![
                NameEntry {
                    value: 0,
                    name: "-".into(),
                    detail: Some("Wind · Status".into())
                },
                NameEntry {
                    value: 1,
                    name: "Whoosh".into(),
                    detail: Some("Wind · 40".into())
                },
                NameEntry {
                    value: 2,
                    name: "Jolt".into(),
                    detail: Some("Volt · 65".into())
                },
                NameEntry {
                    value: 3,
                    name: "Ward".into(),
                    detail: Some("Iron · Status".into())
                },
            ]
        );

        let items = adapter.name_list(&rom, "items").expect("items");
        assert_eq!(
            items,
            vec![
                NameEntry {
                    value: 0,
                    name: "None".into(),
                    detail: None
                },
                NameEntry {
                    value: 1,
                    name: "Salve".into(),
                    detail: Some("Items · 300".into())
                },
                NameEntry {
                    value: 2,
                    name: "Seed".into(),
                    detail: Some("Berries".into())
                },
            ]
        );

        let natures = adapter.name_list(&rom, "natures").expect("natures");
        assert_eq!(
            natures,
            vec![
                NameEntry {
                    value: 0,
                    name: "Steady".into(),
                    detail: Some("Neutral".into())
                },
                NameEntry {
                    value: 1,
                    name: "Fierce".into(),
                    detail: Some("+Guard, -Power".into())
                },
            ]
        );

        // Corrupt a move's type byte out of range -> move names still load cleanly, detail falls back to None.
        let mut bad_meta = rom.clone();
        bad_meta[0x0300 + 12 + 2] = 99;
        let degraded = adapter
            .name_list(&bad_meta, "moves")
            .expect("degraded moves");
        assert_eq!(shown(&degraded), ["-", "Whoosh", "Jolt", "Ward"]);
        assert!(degraded.iter().all(|e| e.detail.is_none()));

        // Corrupt type names table (missing 0xFF terminator) -> moves degrade to detail: None while names survive.
        let mut bad_types = rom.clone();
        bad_types[0x0280..0x0287].fill(0xBB);
        let degraded_types = adapter
            .name_list(&bad_types, "moves")
            .expect("moves without types");
        assert_eq!(shown(&degraded_types), ["-", "Whoosh", "Jolt", "Ward"]);
        assert!(degraded_types.iter().all(|e| e.detail.is_none()));

        // Corrupt an item pocket out of range -> item names still load, detail falls back to None.
        let mut bad_item_meta = rom;
        bad_item_meta[0x0400 + 44 + 26] = 99;
        let degraded_items = adapter
            .name_list(&bad_item_meta, "items")
            .expect("degraded items");
        assert_eq!(shown(&degraded_items), ["None", "Salve", "Seed"]);
        assert!(degraded_items.iter().all(|e| e.detail.is_none()));

        // Profile validation rejects invalid text_len, self-referential label_list, and mismatched detail counts.
        assert!(Gen3Adapter::from_toml(&toml.replace("text_len = 14", "text_len = 45")).is_err());
        assert!(Gen3Adapter::from_toml(
            &toml.replace("label_list = \"types\"", "label_list = \"moves\"")
        )
        .is_err());
        assert!(Gen3Adapter::from_toml(&toml.replace(
            "detail = { labels = [\"Neutral\", \"+Guard, -Power\"] }",
            "detail = { labels = [\"Neutral\"] }"
        ))
        .is_err());
        for bad_count in [3usize, 5usize] {
            let err = Gen3Adapter::from_toml(&toml.replace(
                "offset = 0x0300, stride = 12, count = 4",
                &format!("offset = 0x0300, stride = 12, count = {bad_count}"),
            ))
            .err()
            .expect("mismatched detail.table.count must fail closed");
            assert!(
                err.to_string().contains("detail table count"),
                "unexpected error for count {bad_count}: {err}"
            );
        }
    }
}
