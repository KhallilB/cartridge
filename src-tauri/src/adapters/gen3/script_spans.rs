//! What scripts keep in free space, read from the scripts themselves.

use std::ops::Range;

use crate::adapters::gba_platform::{decode_gba_rom_ptr, FreeSpaceRange};
use crate::adapters::gen3::event_lists::overlaps;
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

    fn touches_free_space(&self, span: &Range<usize>) -> bool {
        let mut ranges = self.free_space.iter();
        ranges.any(|range| overlaps(&range.span(), span))
    }

    /// Adds the parts of `span` that are in free space.
    fn reserve(&mut self, span: &Range<usize>) {
        for range in self.free_space {
            let (start, end) = (span.start.max(range.start), span.end.min(range.end));
            if start < end {
                self.spans.push(start..end);
            }
        }
    }

    /// Whether not knowing what `span` is matters: something keeps it in free space. The original
    /// can run into space that is still empty. That keeps only what was read there.
    fn is_unknown(&self, span: &Range<usize>, came_from_free_space: bool) -> bool {
        let is_new = || self.rom.get(span.clone()) != self.base.get(span.clone());
        came_from_free_space || (self.touches_free_space(span) && is_new())
    }

    /// Adds what the script at `start` keeps in free space, and what is known of it if any part
    /// there can't be read. Outside free space such a part is left out: the original has some too.
    pub(crate) fn follow(&mut self, start: usize) -> Result<(), Unread> {
        self.follow_blocks(vec![start])
    }

    /// The same for the scripts a map runs by itself, listed at `table`.
    pub(crate) fn follow_map_scripts(&mut self, table: usize) -> Result<(), Unread> {
        let (starts, listed) = self.map_script_starts(table);
        listed.and(self.follow_blocks(starts))
    }

    fn follow_blocks(&mut self, mut blocks: Vec<usize>) -> Result<(), Unread> {
        let mut followed = Ok(());
        while let Some(block) = blocks.pop() {
            let read = self.follow_block(block, &mut blocks);
            if read == Err(Unread::TooMany) {
                for start in blocks {
                    self.reserve(&(start..start.saturating_add(1)));
                }
                return read;
            }
            followed = followed.and(read);
        }
        followed
    }

    /// Reads one command after another, into free space or out of it.
    fn follow_block(&mut self, start: usize, blocks: &mut Vec<usize>) -> Result<(), Unread> {
        let mut was_free = self.holding(start).is_some();
        let mut followed = Ok(());
        let mut at = start;
        while at >= self.rom.len() || self.is_first_read(at) {
            let Some(left) = self.left.checked_sub(1) else {
                at = at.saturating_add(1);
                followed = Err(Unread::TooMany);
                break;
            };
            self.left = left;
            let Some((opcode, args, next)) = instruction_at(self.rom, at) else {
                // Only a battle's second byte says how long it is.
                let is_battle = self.rom.get(at) == Some(&OP_TRAINERBATTLE);
                let seen = at..at.saturating_add(if is_battle { 2 } else { 1 });
                if self.is_unknown(&seen, was_free) {
                    followed = Err(Unread::Script);
                }
                at = seen.end;
                break;
            };
            let command = at..next;
            at = next;
            let is_unknown = self.is_unknown(&command, was_free);
            let led = self.follow_pointers(&command, (opcode, args), is_unknown, blocks);
            followed = followed.and(led);
            if lookup_opcode_spec(opcode).is_some_and(|spec| spec.terminates_block) {
                break;
            }
            was_free |= self.touches_free_space(&command);
        }
        self.reserve(&(start..at));
        followed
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

    /// Adds the blocks that a command leads to, and the text and moves it keeps.
    fn follow_pointers(
        &mut self,
        command: &Range<usize>,
        (opcode, args): (u8, &[u8]),
        is_unknown: bool,
        blocks: &mut Vec<usize>,
    ) -> Result<(), Unread> {
        let mut followed = Ok(());
        for &(target, nth) in pointers_in(opcode, args) {
            let site = command.start.saturating_add(1).saturating_add(nth);
            let read = match (self.target(site), target) {
                (Some(to), Target::Code) => {
                    blocks.push(to);
                    Ok(())
                }
                (Some(to), Target::Data(end_marker, most)) => self.keep_data(to, end_marker, most),
                (None, _) if is_unknown => Err(Unread::Script),
                (None, _) => Ok(()),
            };
            followed = followed.and(read);
        }
        followed
    }

    fn keep_data(&mut self, start: usize, end_marker: u8, most: usize) -> Result<(), Unread> {
        let longest = start..start.saturating_add(most).min(self.rom.len());
        if !self.touches_free_space(&longest) {
            return Ok(());
        }
        let bytes = self.rom.get(longest.clone()).unwrap_or_default();
        let len = bytes.iter().position(|&byte| byte == end_marker);
        let Some(len) = len else {
            self.reserve(&longest);
            let was_free = self.holding(start).is_some();
            let is_unknown = self.is_unknown(&longest, was_free);
            return if is_unknown {
                Err(Unread::Script)
            } else {
                Ok(())
            };
        };
        self.reserve(&(start..start.saturating_add(len).saturating_add(1)));
        Ok(())
    }

    /// A list of (kind, address). Two kinds lead to a list of (variable, value, address) instead.
    fn map_script_starts(&mut self, table: usize) -> (Vec<usize>, Result<(), Unread>) {
        const LAST_KIND: u16 = 7;
        const WITH_CONDITIONS: [u16; 2] = [2, 4];
        let mut starts = Vec::new();
        let (scripts, mut listed) = self.entries(table, (1, 5), 1, LAST_KIND);
        for (kind, site) in scripts {
            match self.target(site) {
                Some(list) if WITH_CONDITIONS.contains(&kind) => {
                    let (entries, read) = self.entries(list, (2, 8), 4, u16::MAX);
                    listed = listed.and(read);
                    starts.extend(entries.iter().filter_map(|&(_, site)| self.target(site)));
                }
                Some(start) => starts.push(start),
                None => {}
            }
        }
        (starts, listed)
    }

    /// Each entry's first number and where its address is, up to a first number of 0.
    fn entries(
        &mut self,
        table: usize,
        (number_len, stride): (usize, usize),
        address_at: usize,
        highest: u16,
    ) -> (Vec<(u16, usize)>, Result<(), Unread>) {
        const MOST_ENTRIES: usize = 256;
        let mut entries = Vec::new();
        let mut at = table;
        let mut has_end = false;
        while entries.len() < MOST_ENTRIES {
            let number = at.checked_add(number_len);
            let number = match number.and_then(|to| self.rom.get(at..to)) {
                Some(&[low]) => u16::from(low),
                Some(&[low, high]) => u16::from_le_bytes([low, high]),
                _ => break,
            };
            has_end = number == 0;
            if has_end || number > highest {
                break;
            }
            entries.push((number, at.saturating_add(address_at)));
            at = at.saturating_add(stride);
        }
        let read = table..at.saturating_add(number_len);
        self.reserve(&read);
        let was_free = self.holding(table).is_some();
        let is_unknown = !has_end && self.is_unknown(&read, was_free);
        let listed = if is_unknown {
            Err(Unread::Script)
        } else {
            Ok(())
        };
        (entries, listed)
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
