# Clean-Room Test Fixtures

Automated tests in Cartridge never rely on retail ROMs, BIOS dumps, or external cross-compilers. Instead, `fixtures/homebrew/mod.rs` builds a deterministic 256-byte GBA ROM directly in Rust memory or a temporary directory.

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

## Zero-Binary & Copyright Policy

Do not commit `.gba`, `.sav`, `.bps`, BIOS images, or any copyrighted game assets to git (`.gitignore` blocks binary ROM/save/patch extensions). Always generate test ROMs in memory or a temporary path via `build_homebrew_rom()` or `write_homebrew_rom_to(&path)`.
