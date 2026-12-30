//! How much free space a script takes, read from the script itself.

use std::collections::BTreeSet;
use std::ops::Range;

use crate::adapters::gba_platform::{decode_gba_rom_ptr, FreeSpaceRange};
use crate::adapters::gen3_script::{
    lookup_opcode_spec, read_instruction, read_u32_le, GEN3_MOVEMENT_TERMINATOR,
    GEN3_TEXT_TERMINATOR, MAX_GEN3_TEXT_BYTES, MAX_MOVEMENT_BYTES, OP_APPLYMOVEMENT, OP_CALL,
    OP_CALL_IF, OP_GOTO, OP_GOTO_IF, OP_LOADPOINTER, OP_TRAINERBATTLE,
};

#[derive(Clone, Copy)]
enum Target {
    Code,
    /// Bytes up to and including an end marker, and the most there can be.
    Data(u8, usize),
}

const TEXT: Target = Target::Data(GEN3_TEXT_TERMINATOR, MAX_GEN3_TEXT_BYTES);
const MOVES: Target = Target::Data(GEN3_MOVEMENT_TERMINATOR, MAX_MOVEMENT_BYTES);

/// Every span the script at `start` keeps in free space. What it uses elsewhere is left out.
/// `None` when any part can't be followed, as its real size is then unknown.
pub(crate) fn script_spans(
    rom: &[u8],
    start: usize,
    free_space: &[FreeSpaceRange],
) -> Option<Vec<Range<usize>>> {
    let holding = |at: usize| free_space.iter().find(|r| r.span().contains(&at));
    let mut spans = Vec::new();
    let mut read = BTreeSet::new();
    let mut blocks = vec![start];
    while let Some(block) = blocks.pop() {
        let home = holding(block)?;
        let mut at = block;
        while read.insert(at) {
            let (opcode, args, next) = read_instruction(rom, at).ok()?;
            if next > home.end {
                return None;
            }
            for &(target, nth) in pointers_in(opcode, &args) {
                let pointer = read_u32_le(&args, nth)?;
                let to = decode_gba_rom_ptr(pointer).filter(|&to| to < rom.len())?;
                match (holding(to), target) {
                    (None, _) => {}
                    (Some(_), Target::Code) => blocks.push(to),
                    (Some(range), Target::Data(end_marker, most)) => {
                        let bytes = rom.get(to..range.end)?.iter().take(most);
                        let len = bytes.enumerate().find(|(_, &b)| b == end_marker)?.0;
                        spans.push(to..to.checked_add(len)?.checked_add(1)?);
                    }
                }
            }
            at = next;
            if lookup_opcode_spec(opcode).is_some_and(|spec| spec.terminates_block) {
                break;
            }
        }
        if at > block {
            spans.push(block..at);
        }
    }
    Some(spans)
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
