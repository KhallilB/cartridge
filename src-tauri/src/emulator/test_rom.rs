//! Clean-room test ROM with a battery save and work-RAM activity.

use crate::homebrew_fixture::{build_homebrew_rom, compute_header_checksum, HEADER_SIZE};

pub const EWRAM: u32 = 0x0200_0000;
/// Value the ROM writes to byte 0 of its battery save while KEY_A is held.
pub const SAVED_BYTE: u8 = 0x5A;
/// Data byte the program never reads, so tests can "edit" the ROM harmlessly.
pub const UNUSED_OFFSET: usize = 0x1F0;

// At boot copies save byte 0 to EWRAM[0]; then counts loops in EWRAM[4..8].
// The flash unlock writes land harmlessly in SRAM, so one program covers both chips.
const PROGRAM: [u32; 24] = [
    0xE3A0_040E, // mov r0, #0x0E000000 (save chip)
    0xE3A0_1402, // mov r1, #0x02000000 (EWRAM)
    0xE5D0_2000, // ldrb r2, [r0]
    0xE5C1_2000, // strb r2, [r1]
    0xE3A0_3301, // mov r3, #0x04000000
    0xE283_3E13, // add r3, r3, #0x130 (KEYINPUT)
    0xE3A0_405A, // mov r4, #0x5A
    0xE280_6C55, // add r6, r0, #0x5500
    0xE286_6055, // add r6, r6, #0x55
    0xE280_7C2A, // add r7, r0, #0x2A00
    0xE287_70AA, // add r7, r7, #0xAA
    0xE3A0_80AA, // mov r8, #0xAA
    0xE3A0_9055, // mov r9, #0x55
    0xE3A0_A0A0, // mov r10, #0xA0 (flash program command)
    0xE28B_B001, // loop: add r11, r11, #1
    0xE581_B004, // str r11, [r1, #4]
    0xE1D3_50B0, // ldrh r5, [r3]
    0xE315_0001, // tst r5, #1 (KEY_A active-low)
    0x1AFF_FFFA, // bne loop
    0xE5C6_8000, // strb r8, [r6]
    0xE5C7_9000, // strb r9, [r7]
    0xE5C6_A000, // strb r10, [r6]
    0xE5C0_4000, // strb r4, [r0]
    0xEAFF_FFF5, // b loop
];

/// `game_code` selects the save chip through mGBA's override table (`BPEE` = 1 Mbit flash + RTC).
pub fn build_battery_rom(game_code: &[u8; 4]) -> Vec<u8> {
    assemble(game_code, &PROGRAM)
}

/// Stores each `(address, byte)` once at boot, then idles. mGBA must detect the save chip itself.
pub fn build_poke_rom(pokes: &[(u32, u8)]) -> Vec<u8> {
    let code_words = pokes.len() * 3 + 1;
    let mut words = Vec::new();
    for poke in 0..pokes.len() {
        for register in 0..2 {
            // PC reads two words ahead of the running instruction.
            let offset = (code_words + poke * 2 + register - words.len() - 2) * 4;
            // ldr r<register>, [pc, #offset]
            words.push(0xE59F_0000 | (register << 12 | offset) as u32);
        }
        words.push(0xE5C0_1000); // strb r1, [r0]
    }
    words.push(0xEAFF_FFFE); // b .
    for &(address, byte) in pokes {
        words.extend([address, u32::from(byte)]);
    }
    assemble(b"CHB0", &words)
}

// Turns sound on, starts a 440 Hz square wave on channel 1, then idles.
const TONE: [u32; 15] = [
    0xE3A0_0301, // mov r0, #0x04000000
    0xE3A0_1080, // mov r1, #0x80
    0xE1C0_18B4, // strh r1, [r0, #0x84] (SOUNDCNT_X: sound on, must come first)
    0xE3A0_1CFF, // mov r1, #0xFF00
    0xE381_1077, // orr r1, r1, #0x77
    0xE1C0_18B0, // strh r1, [r0, #0x80] (SOUNDCNT_L: full volume, both sides)
    0xE3A0_1002, // mov r1, #2
    0xE1C0_18B2, // strh r1, [r0, #0x82] (SOUNDCNT_H: full channel 1-4 output)
    0xE3A0_1A0F, // mov r1, #0xF000
    0xE381_1080, // orr r1, r1, #0x80
    0xE1C0_16B2, // strh r1, [r0, #0x62] (half duty, loudest, no fade)
    0xE3A0_1C86, // mov r1, #0x8600
    0xE381_10D6, // orr r1, r1, #0xD6
    0xE1C0_16B4, // strh r1, [r0, #0x64] (440 Hz, start)
    0xEAFF_FFFE, // b .
];

pub fn build_tone_rom() -> Vec<u8> {
    assemble(b"CHB0", &TONE)
}

fn assemble(game_code: &[u8; 4], program: &[u32]) -> Vec<u8> {
    let mut rom = build_homebrew_rom();
    rom.resize(512, 0);
    rom[0xAC..0xB0].copy_from_slice(game_code);
    rom[0xBD] = compute_header_checksum(&rom);
    for (word, slot) in program
        .iter()
        .zip(rom[HEADER_SIZE..].as_chunks_mut::<4>().0)
    {
        slot.copy_from_slice(&word.to_le_bytes());
    }
    rom
}
