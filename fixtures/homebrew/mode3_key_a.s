@ Clean-room GBA Mode 3 + KEY_A input-reactive ROM source.
@ Matches the little-endian ARM7TDMI words emitted by fixtures/homebrew/mod.rs.

    .arm
    .text
    .global _start

_start:
    b       loop_entry          @ 0x00: 0xEA00002E -> PC+8 (0x08) + 0xB8 = 0xC0
    .space  156, 0              @ 0x04..0xA0: zeroed (no copyrighted logo)
    .ascii  "CARTRIDGE_HB"      @ 0xA0..0xAC: 12-byte title
    .ascii  "CHB0"              @ 0xAC..0xB0: 4-byte game code
    .ascii  "00"                @ 0xB0..0xB2: 2-byte maker code
    .byte   0x96                @ 0xB2: fixed GBA header byte
    .space  10, 0               @ 0xB3..0xBD: unit/device/reserved/version
    .byte   0x76                @ 0xBD: complement checksum over 0xA0..0xBC
    .space  2, 0                @ 0xBE..0xC0: reserved

loop_entry:
    mov     r0, #0x04000000     @ 0xC0: 0xE3A00301 (DISPCNT base)
    mov     r1, #0x0400         @ 0xC4: 0xE3A01B01 (BG2 enable)
    orr     r1, r1, #0x03       @ 0xC8: 0xE3811003 (Mode 3 bitmap)
    strh    r1, [r0]            @ 0xCC: 0xE1C010B0 (write DISPCNT = 0x0403)
    add     r2, r0, #0x0130     @ 0xD0: 0xE2802E13 (KEYINPUT = 0x04000130)
    mov     r4, #0x06000000     @ 0xD4: 0xE3A04406 (Mode 3 VRAM = 0x06000000)

loop_frame:
    ldrh    r3, [r2]            @ 0xD8: 0xE1D230B0 (read KEYINPUT)
    tst     r3, #0x01           @ 0xDC: 0xE3130001 (bit 0 = KEY_A, 0 is pressed)
    moveq   r6, #0x03E0         @ 0xE0: 0x03A06E3E (BGR555 green when pressed)
    movne   r6, #0x001F         @ 0xE4: 0x13A0601F (BGR555 red when released)
    mov     r7, r4              @ 0xE8: 0xE1A07004 (VRAM write cursor)
    mov     r5, #0x9600         @ 0xEC: 0xE3A05C96 (240 * 160 = 38400 pixels)

fill_loop:
    strh    r6, [r7], #2        @ 0xF0: 0xE0C760B2 (write BGR555 pixel, r7 += 2)
    subs    r5, r5, #1          @ 0xF4: 0xE2555001 (decrement pixel count)
    bne     fill_loop           @ 0xF8: 0x1AFFFFFC (PC+8 0x100 - 0x10 = 0xF0)
    b       loop_frame          @ 0xFC: 0xEAFFFFF5 (PC+8 0x104 - 0x2C = 0xD8)
