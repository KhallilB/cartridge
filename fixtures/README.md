# Clean-Room Test Fixtures

Automated tests in Cartridge never rely on retail ROMs or BIOS dumps, and none of them needs a cross-compiler. One optional check uses `clang` when it is there. Instead, `fixtures/homebrew/mod.rs` builds a deterministic 256-byte GBA ROM directly in Rust memory or a temporary directory.

## Homebrew ROM (`cartridge_lib::homebrew_fixture`)

- **Source:** [mode3_key_a.s](homebrew/mode3_key_a.s) (word-for-word reference for the 16 ARM7TDMI instructions emitted at `0x080000C0`)
- **Generator:** [mod.rs](homebrew/mod.rs) (`build_homebrew_rom`, `write_homebrew_rom_to`)
- **Deterministic SHA-256:** `32914ed2e73b4e34ca582f56f97ce4886d7c2d5a5ca2f8eaa5321980417b1f07`

### Visual & Input Behavior

1. Configures `DISPCNT` (`0x04000000`) to `0x0403` (Mode 3 240x160 15-bit bitmap with BG2 enabled).
2. Polls `KEYINPUT` (`0x04000130`) bit 0 (`KEY_A`, active-low).
3. Fills Mode 3 VRAM (`0x06000000`, 38,400 halfwords) with BGR555 red (`0x001F`) when `KEY_A` is released, or BGR555 green (`0x03E0`) when `KEY_A` is pressed, then loops.

### Header & Complement Checksum

The 192-byte GBA header (`0x00..0xC0`) starts with `0xEA00002E` (`b 0x080000C0`), leaves the Nintendo logo region (`0x04..0xA0`) zeroed, sets title `CARTRIDGE_HB`, game code `CHB0`, maker `00`, and fixed byte `0x96`, and writes the GBA complement checksum at `0xBD`:

```rust
0u8.wrapping_sub(rom[0xA0..=0xBC].iter().fold(0u8, |a, &b| a.wrapping_add(b)).wrapping_add(0x19))
```

For `CARTRIDGE_HB` / `CHB0` / `00` / `0x96`, this yields `0x76`.

## Play-Test Game (`cartridge_lib::play_test_fixture`)

A made-up game for checking the emulator, the controls, the sound and the clock, on the desktop and the iPhone.

- **Source:** [play_test.s](play_test/play_test.s)
- **Generator:** [mod.rs](play_test/mod.rs) (`build_play_test_game`). It holds the assembled words, and says where to look in the picture: `square_centre` for a key, and named places and colours for the rest.

| On screen | What it does |
| --- | --- |
| Ten squares, laid out like a controller | Each is lit while its key is held |
| White dot | The D-pad moves it one pixel a frame, up to the edges of its field |
| Cyan bar | Moves one pixel a frame and crosses in 240 frames |
| Green blocks | One for each press of Start, up to 60, shown while Select is held. Kept in the save chip |
| Magenta blocks | One for each second past the minute on the cartridge clock |

A plays 440 Hz and B plays 880 Hz while held.

Its header code, `CTPT`, is our own, so an emulator must be told that the game has a 1 Mbit flash chip and a clock. Rust tests do that with `MgbaCore::fit_save_chip_and_clock`.

After editing the source, run the check that compares it with the words:

```bash
cargo test -p cartridge the_committed_words_match_the_source
```

It fails and prints the new `PROGRAM` to paste into `mod.rs`. If it says the headers differ, the header in one of the two files changed. It needs a `clang` that can build for `armv4t`. Without one it prints `SKIPPED`, except in CI on Linux, where it fails.

## Shared Moment (`shared/moment.bin`)

A made-up moment, with short text where a real save and state would be. The desktop and the iPhone must both read it to the same fields and write it back unchanged. The layout and the order of refusals are in [the plan](../docs/superpowers/plans/2026-12-24-iphone-play.md), Task 6.

## Shared Numbers (`shared/*.json`)

The springs, colour schemes, key bits and controller defaults, so the iPhone moves and looks like the desktop. TypeScript, Rust and Swift tests read them. After changing one on the desktop, write the files again:

```bash
node scripts/shared-fixtures.mjs
```

The iPhone's own actions (`fast`, `tray`, `loadVersion`) are decided in `controller-defaults.json`, and the script keeps them.

`bundle-suggestion.json` is a suggestion for the practice game, as the runtime lists it for the app. A Rust test makes it again and prints the new one when it differs. A TypeScript test reads it as the app does.

## Zero-Binary & Copyright Policy

Do not commit `.gba`, `.sav`, `.bps`, BIOS images, or any copyrighted game assets to git (`.gitignore` blocks binary ROM/save/patch extensions). Always generate test ROMs in memory or a temporary path via `build_homebrew_rom()`, `build_play_test_game()` or `write_homebrew_rom_to(&path)`.
