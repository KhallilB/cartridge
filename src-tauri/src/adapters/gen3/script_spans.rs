//! What scripts keep in free space, read from the scripts themselves.

use std::ops::Range;

use crate::adapters::gba_platform::{decode_gba_rom_ptr, FreeSpaceRange};
use crate::adapters::gen3_script::{
    instruction_at, lookup_opcode_spec, read_u32_le, GEN3_MOVEMENT_TERMINATOR,
    GEN3_TEXT_TERMINATOR, MAX_GEN3_TEXT_BYTES, MAX_MOVEMENT_BYTES, OP_APPLYMOVEMENT, OP_CALL,
    OP_CALL_IF, OP_GOTO, OP_GOTO_IF, OP_LOADPOINTER, OP_TRAINERBATTLE,
};

/// Far more than a game's scripts hold together, but few enough to read at once.
pub(super) const MOST_COMMANDS: usize = 1_000_000;

#[derive(Clone, Copy)]
enum Target {
    Code,
    /// Bytes up to and including an end marker, and the most there can be.
    Data(u8, usize),
}

const TEXT: Target = Target::Data(GEN3_TEXT_TERMINATOR, MAX_GEN3_TEXT_BYTES);
const MOVES: Target = Target::Data(GEN3_MOVEMENT_TERMINATOR, MAX_MOVEMENT_BYTES);

/// Why what a script keeps in free space isn't known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unread {
    Script,
    TooMany,
}

/// Reads any number of scripts, each command once however many of them share it.
pub(crate) struct ScriptWalk<'a> {
    rom: &'a [u8],
    base: &'a [u8],
    free_space: &'a [FreeSpaceRange],
    /// One bit for each byte of the game: whether a command there was read.
    read: Vec<u64>,
    left: usize,
    pub(crate) spans: Vec<Range<usize>>,
}

impl<'a> ScriptWalk<'a> {
    pub(crate) fn new(rom: &'a [u8], base: &'a [u8], free_space: &'a [FreeSpaceRange]) -> Self {
        Self {
            rom,
            base,
            free_space,
            read: vec![0; rom.len().div_ceil(64)],
            left: MOST_COMMANDS,
            spans: Vec::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn commands_read(&self) -> usize {
        MOST_COMMANDS - self.left
    }

    fn holding(&self, at: usize) -> Option<&'a FreeSpaceRange> {
        self.free_space.iter().find(|r| r.span().contains(&at))
    }

    /// Where the pointer at `site` leads. The original's own pointers can't lead into free space,
    /// which was empty then, so one that seems to isn't really a pointer.
    pub(crate) fn target(&self, site: usize) -> Option<usize> {
        let end = site.checked_add(4)?;
        let pointer = self.rom.get(site..end)?;
        let to = decode_gba_rom_ptr(read_u32_le(pointer, 0)?).filter(|&to| to < self.rom.len())?;
        let is_original = self.holding(site).is_none() && self.base.get(site..end) == Some(pointer);
        (!is_original || self.holding(to).is_none()).then_some(to)
    }

    /// Adds every span the script at `start` keeps in free space, or none if any can't be read.
    /// Outside free space, a part that can't be read is only left out: the original has some too.
    pub(crate) fn follow(&mut self, start: usize) -> Result<(), Unread> {
        let known = self.spans.len();
        let followed = self.follow_blocks(vec![start]);
        if followed.is_err() {
            self.spans.truncate(known);
        }
        followed
    }

    /// The same for the scripts a map runs by itself, listed at `table`.
    pub(crate) fn follow_map_scripts(&mut self, table: usize) -> Result<(), Unread> {
        let known = self.spans.len();
        let followed = self
            .map_script_starts(table)
            .and_then(|starts| self.follow_blocks(starts));
        if followed.is_err() {
            self.spans.truncate(known);
        }
        followed
    }

    fn follow_blocks(&mut self, mut blocks: Vec<usize>) -> Result<(), Unread> {
        while let Some(block) = blocks.pop() {
            let home = self.holding(block);
            let mut at = block;
            while self.is_first_read(at) {
                self.left = self.left.checked_sub(1).ok_or(Unread::TooMany)?;
                let Some((next, ends)) = self.command(at, home, &mut blocks)? else {
                    break;
                };
                at = next;
                if ends {
                    break;
                }
            }
            if home.is_some() && at > block {
                self.spans.push(block..at);
            }
        }
        Ok(())
    }

    fn is_first_read(&mut self, at: usize) -> bool {
        let bit = 1u64 << (at % 64);
        match self.read.get_mut(at / 64) {
            Some(word) if *word & bit == 0 => {
                *word |= bit;
                true
            }
            _ => false,
        }
    }

    /// Where the next command is, and whether this one ends the block. `None` for one outside
    /// free space that can't be read.
    fn command(
        &mut self,
        at: usize,
        home: Option<&FreeSpaceRange>,
        blocks: &mut Vec<usize>,
    ) -> Result<Option<(usize, bool)>, Unread> {
        let unread = || home.map_or(Ok(None), |_| Err(Unread::Script));
        let Some((opcode, args, next)) = instruction_at(self.rom, at) else {
            return unread();
        };
        if home.is_some_and(|home| next > home.end) {
            return unread();
        }
        for &(target, nth) in pointers_in(opcode, args) {
            let site = at.saturating_add(1).saturating_add(nth);
            match (self.target(site), target) {
                (Some(to), Target::Code) => blocks.push(to),
                (Some(to), Target::Data(end_marker, most)) => {
                    let Some(range) = self.holding(to) else {
                        continue;
                    };
                    let bytes = self.rom.get(to..range.end).unwrap_or_default();
                    let mut bytes = bytes.iter().take(most);
                    let len = bytes.position(|&b| b == end_marker);
                    let len = len.ok_or(Unread::Script)?.saturating_add(1);
                    self.spans.push(to..to.saturating_add(len));
                }
                (None, _) if home.is_some() => return Err(Unread::Script),
                (None, _) => {}
            }
        }
        let ends = lookup_opcode_spec(opcode).is_some_and(|spec| spec.terminates_block);
        Ok(Some((next, ends)))
    }

    /// A list of (kind, address). Two kinds lead to a list of (variable, value, address) instead.
    fn map_script_starts(&mut self, table: usize) -> Result<Vec<usize>, Unread> {
        const LAST_KIND: u16 = 7;
        const WITH_CONDITIONS: [u16; 2] = [2, 4];
        let mut starts = Vec::new();
        for (kind, site) in self.entries(table, (1, 5), 1, LAST_KIND)? {
            match self.target(site) {
                Some(list) if WITH_CONDITIONS.contains(&kind) => {
                    let entries = self.entries(list, (2, 8), 4, u16::MAX)?;
                    starts.extend(entries.iter().filter_map(|&(_, site)| self.target(site)));
                }
                Some(start) => starts.push(start),
                None => {}
            }
        }
        Ok(starts)
    }

    /// Each entry's first number and where its address is, up to a first number of 0.
    fn entries(
        &mut self,
        table: usize,
        (number_len, stride): (usize, usize),
        address_at: usize,
        highest: u16,
    ) -> Result<Vec<(u16, usize)>, Unread> {
        const MOST_ENTRIES: usize = 256;
        let home = self.holding(table);
        let end = home.map_or(self.rom.len(), |home| home.end);
        let mut entries = Vec::new();
        let mut at = table;
        while entries.len() < MOST_ENTRIES {
            let number = at.checked_add(number_len).filter(|&to| to <= end);
            let number = number.and_then(|to| self.rom.get(at..to));
            let number = match number {
                Some(&[low]) => u16::from(low),
                Some(&[low, high]) => u16::from_le_bytes([low, high]),
                _ => break,
            };
            if number == 0 {
                if home.is_some() {
                    self.spans.push(table..at.saturating_add(number_len));
                }
                return Ok(entries);
            }
            if number > highest {
                break;
            }
            entries.push((number, at.saturating_add(address_at)));
            at = at.saturating_add(stride);
        }
        home.map_or(Ok(entries), |_| Err(Unread::Script))
    }
}

/// Every span one script keeps in free space, or `None` when any can't be read.
#[cfg(test)]
pub(crate) fn script_spans(
    rom: &[u8],
    base: &[u8],
    start: usize,
    free_space: &[FreeSpaceRange],
) -> Option<Vec<Range<usize>>> {
    let mut walk = ScriptWalk::new(rom, base, free_space);
    walk.holding(start)?;
    walk.follow(start).ok()?;
    Some(walk.spans)
}

/// Each address a command holds, by where it is in the command's values.
fn pointers_in(opcode: u8, args: &[u8]) -> &'static [(Target, usize)] {
    use Target::Code;
    match (opcode, args.first()) {
        (OP_CALL | OP_GOTO, _) => &[(Code, 0)],
        (OP_GOTO_IF | OP_CALL_IF, _) => &[(Code, 1)],
        (OP_LOADPOINTER, _) => &[(TEXT, 1)],
        (OP_APPLYMOVEMENT, _) => &[(MOVES, 2)],
        (OP_TRAINERBATTLE, Some(0 | 5 | 9)) => &[(TEXT, 5), (TEXT, 9)],
        (OP_TRAINERBATTLE, Some(1 | 2)) => &[(TEXT, 5), (TEXT, 9), (Code, 13)],
        (OP_TRAINERBATTLE, Some(3)) => &[(TEXT, 5)],
        (OP_TRAINERBATTLE, Some(4 | 7)) => &[(TEXT, 5), (TEXT, 9), (TEXT, 13)],
        (OP_TRAINERBATTLE, Some(6 | 8)) => &[(TEXT, 5), (TEXT, 9), (TEXT, 13), (Code, 17)],
        _ => &[],
    }
}
