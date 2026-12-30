//! How much free space a script takes, read from the script itself.

use std::collections::BTreeSet;
use std::ops::Range;

use crate::adapters::gba_platform::{decode_gba_rom_ptr, FreeSpaceRange};
use crate::adapters::gen3_script::{
    lookup_opcode_spec, read_instruction, read_u32_le, GEN3_MOVEMENT_TERMINATOR,
    GEN3_TEXT_TERMINATOR, MAX_GEN3_TEXT_BYTES, MAX_MOVEMENT_BYTES, OP_APPLYMOVEMENT, OP_CALL,
    OP_GOTO, OP_GOTO_IF, OP_LOADPOINTER, OP_TRAINERBATTLE, TRAINER_BATTLE_NO_INTRO,
};

enum Target {
    Code,
    /// Bytes up to and including an end marker, and the most there can be.
    Data(u8, usize),
}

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
            if let Some((target, pointer)) = pointer_in(opcode, &args)? {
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

/// The one pointer a command holds, if any. `None` for a battle whose pointers aren't known.
fn pointer_in(opcode: u8, args: &[u8]) -> Option<Option<(Target, u32)>> {
    let (target, at) = match opcode {
        OP_CALL | OP_GOTO => (Target::Code, 0),
        OP_GOTO_IF => (Target::Code, 1),
        OP_LOADPOINTER => (Target::Data(GEN3_TEXT_TERMINATOR, MAX_GEN3_TEXT_BYTES), 1),
        OP_APPLYMOVEMENT => (
            Target::Data(GEN3_MOVEMENT_TERMINATOR, MAX_MOVEMENT_BYTES),
            2,
        ),
        OP_TRAINERBATTLE if args.first() == Some(&TRAINER_BATTLE_NO_INTRO) => {
            (Target::Data(GEN3_TEXT_TERMINATOR, MAX_GEN3_TEXT_BYTES), 5)
        }
        OP_TRAINERBATTLE => return None,
        _ => return Some(None),
    };
    Some(Some((target, read_u32_le(args, at)?)))
}
