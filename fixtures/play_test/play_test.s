@ A made-up game that answers every key. Original work: no logo, art or code from any real game.
@ fixtures/play_test/mod.rs holds these bytes from 0xC0 on. A test compares the two.

    .equ KEY_A, 0x001
    .equ KEY_B, 0x002
    .equ KEY_SELECT, 0x004
    .equ KEY_START, 0x008
    .equ KEY_RIGHT, 0x010
    .equ KEY_LEFT, 0x020
    .equ KEY_UP, 0x040
    .equ KEY_DOWN, 0x080

    @ The picture. Colours are blue, green, red, five bits each.
    .equ SCREEN_WIDTH, 240
    .equ SCREEN_HEIGHT, 160
    .equ SQUARE_SIZE, 16
    .equ SQUARE_LIT, 0x03FF
    .equ SQUARE_UNLIT, 0x294A
    .equ DOT_SIZE, 4
    .equ DOT_MIN_X, 76
    .equ DOT_MAX_X, 160
    .equ DOT_MIN_Y, 8
    .equ DOT_MAX_Y, 88
    .equ DOT_COLOUR, 0x7FFF
    .equ FIELD_COLOUR, 0x0C63
    .equ ROW_HEIGHT, 8
    .equ BAR_TOP, 122
    .equ BAR_WIDTH, 4
    .equ BAR_COLOUR, 0x7FE0
    .equ COUNTER_TOP, 134
    .equ COUNTER_COLOUR, 0x03E0
    .equ COUNTER_MAX, 60
    .equ CLOCK_TOP, 146
    .equ CLOCK_COLOUR, 0x7C1F
    .equ BLOCK_WIDTH, 3         @ blocks start every 4 pixels, so 60 fill a row

    @ Hardware.
    .equ IO, 0x04000000
    .equ VCOUNT, 0x06
    .equ SOUND1_SHAPE, 0x62
    .equ SOUND1_PITCH, 0x64
    .equ SOUND2_SHAPE, 0x68
    .equ SOUND2_PITCH, 0x6C
    .equ SOUND_SIDES, 0x80
    .equ SOUND_MIX, 0x82
    .equ SOUND_ON, 0x84
    .equ DMA3_FROM, 0xD4
    .equ DMA3_TO, 0xD8
    .equ DMA3_START, 0xDC
    .equ WORK_RAM, 0x03000000
    .equ PICTURE, 0x06000000
    .equ CLOCK_PORT, 0x080000C4
    .equ SAVE_CHIP, 0x0E000000
    .equ SAVE_UNLOCK_1, 0x0E005555
    .equ SAVE_UNLOCK_2, 0x0E002AAA

    .equ LOUD_SQUARE_WAVE, 0xF080
    .equ PLAY_440_HZ, 0x86D6
    .equ PLAY_880_HZ, 0x876B

    .arm
    .text

@ `bl` would need a linker to fill in where it goes.
    .macro  call where
    mov     lr, pc
    b       \where
    .endm

    b       entry
    .space  156                 @ the logo area stays empty
    .ascii  "MADE UP GAME"
    .ascii  "BPEE"              @ mGBA gives this code a 1 Mbit save chip and a clock
    .ascii  "00"
    .byte   0x96
    .space  10
    .byte   0xBF                @ header checksum
    .space  2

entry:                          @ mGBA wants this exact jump, or takes the game for a link cable one
    b       start
    .space  28                  @ the clock's port covers 0xC4 to 0xC9

@ r5 hardware, r6 keys last frame, r7 keys now, r8 and r9 dot, r10 bar, r11 counter
start:
    mov     r5, #IO
    add     r1, r5, #0x200
    ldr     r0, =0x4317         @ fast cartridge reads
    strh    r0, [r1, #4]
    ldr     r0, =0x0403         @ mode 3, one 15-bit colour per pixel
    strh    r0, [r5]
    mov     r0, #0x80
    strh    r0, [r5, #SOUND_ON]
    ldr     r0, =0x3377         @ channels 1 and 2 on both sides
    strh    r0, [r5, #SOUND_SIDES]
    mov     r0, #2
    strh    r0, [r5, #SOUND_MIX]

    mov     r0, #DOT_MIN_X
    mov     r1, #DOT_MIN_Y
    mov     r2, #DOT_MAX_X - DOT_MIN_X + DOT_SIZE
    mov     r3, #DOT_MAX_Y - DOT_MIN_Y + DOT_SIZE
    ldr     r4, =FIELD_COLOUR
    call    fill

    mov     r0, #SAVE_CHIP
    ldrb    r11, [r0]
    cmp     r11, #COUNTER_MAX
    movhi   r11, #0             @ an empty chip reads 0xFF
    mov     r6, #0
    mov     r8, #(DOT_MIN_X + DOT_MAX_X) / 2
    mov     r9, #(DOT_MIN_Y + DOT_MAX_Y) / 2
    mov     r10, #SCREEN_WIDTH - 1

frame:
1:  ldrh    r0, [r5, #VCOUNT]
    cmp     r0, #SCREEN_HEIGHT
    bhs     1b
2:  ldrh    r0, [r5, #VCOUNT]
    cmp     r0, #SCREEN_HEIGHT
    blo     2b

    add     r0, r5, #0x100
    ldrh    r0, [r0, #0x30]     @ a held key reads 0
    mvn     r0, r0
    mov     r7, r0, lsl #22
    mov     r7, r7, lsr #22

    ldr     r4, =FIELD_COLOUR
    call    draw_dot
    tst     r7, #KEY_RIGHT
    addne   r8, r8, #1
    tst     r7, #KEY_LEFT
    subne   r8, r8, #1
    cmp     r8, #DOT_MIN_X
    movlo   r8, #DOT_MIN_X
    cmp     r8, #DOT_MAX_X
    movhi   r8, #DOT_MAX_X
    tst     r7, #KEY_DOWN
    addne   r9, r9, #1
    tst     r7, #KEY_UP
    subne   r9, r9, #1
    cmp     r9, #DOT_MIN_Y
    movlo   r9, #DOT_MIN_Y
    cmp     r9, #DOT_MAX_Y
    movhi   r9, #DOT_MAX_Y
    ldr     r4, =DOT_COLOUR
    call    draw_dot

    push    {r6, r7}
    adr     r6, squares
1:  ldrb    r0, [r6], #1
    cmp     r0, #0
    beq     2f
    ldrb    r1, [r6], #1
    mov     r2, #SQUARE_SIZE
    mov     r3, #SQUARE_SIZE
    movs    r7, r7, lsr #1
    ldrcs   r4, =SQUARE_LIT
    ldrcc   r4, =SQUARE_UNLIT
    call    fill
    b       1b
2:  pop     {r6, r7}

    mov     r0, r10
    mov     r1, #BAR_TOP
    mov     r2, #1
    mov     r3, #ROW_HEIGHT
    mov     r4, #0
    call    fill
    add     r10, r10, #1
    cmp     r10, #SCREEN_WIDTH
    moveq   r10, #0
    mov     r0, r10
    mov     r1, #BAR_TOP
    rsb     r2, r10, #SCREEN_WIDTH
    cmp     r2, #BAR_WIDTH
    movhi   r2, #BAR_WIDTH
    mov     r3, #ROW_HEIGHT
    ldr     r4, =BAR_COLOUR
    call    fill

    call    read_seconds
    mov     r1, #CLOCK_TOP
    ldr     r4, =CLOCK_COLOUR
    call    draw_blocks

    bic     r0, r7, r6
    tst     r0, #KEY_START
    beq     1f
    cmp     r11, #COUNTER_MAX
    addlo   r11, r11, #1
1:  ands    r0, r7, #KEY_SELECT
    movne   r0, r11
    mov     r1, #COUNTER_TOP
    ldr     r4, =COUNTER_COLOUR
    call    draw_blocks

    eor     r0, r7, r6          @ only a change touches the sound, so a held note is steady
    tst     r0, #KEY_A
    beq     1f
    ands    r1, r7, #KEY_A
    ldrne   r1, =LOUD_SQUARE_WAVE
    strh    r1, [r5, #SOUND1_SHAPE]
    ldrne   r1, =PLAY_440_HZ
    strhne  r1, [r5, #SOUND1_PITCH]
1:  tst     r0, #KEY_B
    beq     1f
    ands    r1, r7, #KEY_B
    ldrne   r1, =LOUD_SQUARE_WAVE
    strh    r1, [r5, #SOUND2_SHAPE]
    ldrne   r1, =PLAY_880_HZ
    strhne  r1, [r5, #SOUND2_PITCH]

1:  bic     r0, r7, r6          @ saving is slow, so it comes after the drawing
    tst     r0, #KEY_START
    beq     1f
    call    save_counter
1:  mov     r6, r7
    b       frame

@ x and y of each square, in key bit order, ending with 0
squares:
    .byte   212, 44             @ A
    .byte   180, 64             @ B
    .byte   92, 100             @ Select
    .byte   132, 100            @ Start
    .byte   52, 56              @ Right
    .byte   12, 56              @ Left
    .byte   32, 36              @ Up
    .byte   32, 76              @ Down
    .byte   216, 8              @ R
    .byte   8, 8                @ L
    .byte   0
    .balign 4, 0

draw_dot:                       @ r4 colour
    mov     r0, r8
    mov     r1, r9
    mov     r2, #DOT_SIZE
    mov     r3, #DOT_SIZE

@ r0 left, r1 top, r2 width (never 0), r3 height, r4 colour. Changes r0 to r3 and r12.
fill:
    mov     r12, #WORK_RAM
    strh    r4, [r12]           @ the copy below repeats this one pixel
    rsb     r1, r1, r1, lsl #4  @ 480 bytes a line
    add     r0, r0, r1, lsl #4
    mov     r1, #PICTURE
    add     r0, r1, r0, lsl #1
    orr     r2, r2, #0x81000000
1:  str     r12, [r5, #DMA3_FROM]
    str     r0, [r5, #DMA3_TO]
    str     r2, [r5, #DMA3_START]
    add     r0, r0, #SCREEN_WIDTH * 2
    subs    r3, r3, #1
    bne     1b
    bx      lr

@ r0 how many blocks, r1 top, r4 colour
draw_blocks:
    push    {r4, r6, r7, lr}
    mov     r6, r0
    mov     r7, r1
    mov     r0, #0
    mov     r2, #SCREEN_WIDTH
    mov     r3, #ROW_HEIGHT
    mov     r4, #0
    call    fill
    ldr     r4, [sp]
1:  subs    r6, r6, #1
    popmi   {r4, r6, r7, pc}
    mov     r0, r6, lsl #2
    mov     r1, r7
    mov     r2, #BLOCK_WIDTH
    mov     r3, #ROW_HEIGHT
    call    fill
    b       1b

@ Port pins: 1 tick, 2 data, 4 select. Returns the clock's seconds in r0.
read_seconds:
    ldr     r3, =CLOCK_PORT
    mov     r1, #1
    strh    r1, [r3, #4]        @ let the port be read
    mov     r1, #7
    strh    r1, [r3, #2]        @ all pins out
    mov     r1, #1
    strh    r1, [r3]
    mov     r1, #5
    strh    r1, [r3]
    mov     r2, #0xE6           @ ask for hour, minute, second
    mov     r12, #8
1:  and     r1, r2, #1
    mov     r1, r1, lsl #1
    orr     r1, r1, #4
    strh    r1, [r3]
    orr     r1, r1, #1
    strh    r1, [r3]
    mov     r2, r2, lsr #1
    subs    r12, r12, #1
    bne     1b
    mov     r1, #5
    strh    r1, [r3, #2]        @ data pin in
    mov     r12, #24
1:  mov     r1, #4
    strh    r1, [r3]
    mov     r1, #5
    strh    r1, [r3]
    ldrh    r1, [r3]
    mov     r2, r2, lsr #1
    tst     r1, #2
    orrne   r2, r2, #0x80000000
    subs    r12, r12, #1
    bne     1b
    mov     r1, #1
    strh    r1, [r3]
    mov     r0, r2, lsr #28     @ seconds came last, as two decimal digits
    mov     r1, r2, lsl #4
    add     r0, r0, r0, lsl #2
    mov     r0, r0, lsl #1
    add     r0, r0, r1, lsr #28
    bx      lr

@ A written byte can only be changed by erasing its sector first.
save_counter:
    push    {lr}
    ldr     r1, =SAVE_UNLOCK_1
    mov     r0, #0x80
    call    save_command
    mov     r1, #SAVE_CHIP
    mov     r0, #0x30
    call    save_command
1:  ldrb    r0, [r1]
    cmp     r0, #0xFF
    bne     1b
    ldr     r1, =SAVE_UNLOCK_1
    mov     r0, #0xA0
    call    save_command
    mov     r1, #SAVE_CHIP
    strb    r11, [r1]
1:  ldrb    r0, [r1]
    cmp     r0, r11
    bne     1b
    pop     {pc}

save_command:                   @ r0 command, r1 where it goes
    ldr     r2, =SAVE_UNLOCK_1
    mov     r3, #0xAA
    strb    r3, [r2]
    ldr     r2, =SAVE_UNLOCK_2
    mov     r3, #0x55
    strb    r3, [r2]
    strb    r0, [r1]
    bx      lr

    .pool
    .balign 2048, 0             @ mGBA takes any size but a power of two for a bad copy
