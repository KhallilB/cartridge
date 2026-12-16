use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub const HEADER_SIZE: usize = 0xC0;
pub const EXPECTED_SHA256: &str =
    "32914ed2e73b4e34ca582f56f97ce4886d7c2d5a5ca2f8eaa5321980417b1f07";

const ENTRY_BRANCH_0XC0: u32 = 0xEA00_002E;
const TITLE: &[u8; 12] = b"CARTRIDGE_HB";
const GAME_CODE: &[u8; 4] = b"CHB0";
const MAKER_CODE: &[u8; 2] = b"00";
const FIXED_HEADER_BYTE: u8 = 0x96;

// Clean-room ARM7TDMI loop placed at 0x080000C0; matches fixtures/homebrew/mode3_key_a.s word-for-word.
const MODE3_KEY_A_PROGRAM: [u32; 16] = [
    0xE3A0_0301, // 0xC0: mov r0, #0x04000000 (I/O base / DISPCNT)
    0xE3A0_1B01, // 0xC4: mov r1, #0x0400 (BG2 enable)
    0xE381_1003, // 0xC8: orr r1, r1, #0x03 (Mode 3)
    0xE1C0_10B0, // 0xCC: strh r1, [r0] (DISPCNT = 0x0403)
    0xE280_2E13, // 0xD0: add r2, r0, #0x0130 (KEYINPUT)
    0xE3A0_4406, // 0xD4: mov r4, #0x06000000 (Mode 3 VRAM base)
    0xE1D2_30B0, // 0xD8: ldrh r3, [r2] (loop_frame: poll KEYINPUT)
    0xE313_0001, // 0xDC: tst r3, #0x01 (KEY_A active-low: 0 = pressed)
    0x03A0_6E3E, // 0xE0: moveq r6, #0x03E0 (BGR555 green when pressed)
    0x13A0_601F, // 0xE4: movne r6, #0x001F (BGR555 red when released)
    0xE1A0_7004, // 0xE8: mov r7, r4 (VRAM cursor)
    0xE3A0_5C96, // 0xEC: mov r5, #0x9600 (240 * 160 = 38400 pixels)
    0xE0C7_60B2, // 0xF0: strh r6, [r7], #2 (fill_loop)
    0xE255_5001, // 0xF4: subs r5, r5, #1
    0x1AFF_FFFC, // 0xF8: bne fill_loop
    0xEAFF_FFF5, // 0xFC: b loop_frame
];

/// Build the deterministic 256-byte clean-room GBA homebrew test ROM in memory.
pub fn build_homebrew_rom() -> Vec<u8> {
    let mut rom = vec![0u8; HEADER_SIZE + MODE3_KEY_A_PROGRAM.len() * 4];
    rom[0x00..0x04].copy_from_slice(&ENTRY_BRANCH_0XC0.to_le_bytes());
    // 0x04..0xA0 stays zeroed so no copyrighted Nintendo logo bytes are emitted.
    rom[0xA0..0xAC].copy_from_slice(TITLE);
    rom[0xAC..0xB0].copy_from_slice(GAME_CODE);
    rom[0xB0..0xB2].copy_from_slice(MAKER_CODE);
    rom[0xB2] = FIXED_HEADER_BYTE;
    rom[0xBD] = compute_header_checksum(&rom);

    for (idx, word) in MODE3_KEY_A_PROGRAM.iter().enumerate() {
        let offset = HEADER_SIZE + idx * 4;
        rom[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
    }
    rom
}

/// Compute the GBA header complement checksum over `0xA0..=0xBC`.
pub fn compute_header_checksum(rom: &[u8]) -> u8 {
    assert!(
        rom.len() > 0xBC,
        "ROM slice must cover header bytes 0xA0..=0xBC"
    );
    let sum = rom[0xA0..=0xBC]
        .iter()
        .fold(0u8, |acc, &byte| acc.wrapping_add(byte));
    0u8.wrapping_sub(sum.wrapping_add(0x19))
}

/// Verify the 192-byte GBA header length and complement checksum at `0xBD`.
pub fn verify_header_checksum(rom: &[u8]) -> bool {
    rom.len() >= HEADER_SIZE && rom[0xBD] == compute_header_checksum(rom)
}

/// Return the lowercase hexadecimal SHA-256 digest of a ROM image.
pub fn rom_sha256_hex(rom: &[u8]) -> String {
    let digest = Sha256::digest(rom);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Write the clean-room homebrew ROM to `path`, creating parent directories if needed.
pub fn write_homebrew_rom_to(path: &Path) -> io::Result<PathBuf> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, build_homebrew_rom())?;
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_homebrew_rom_has_valid_header_and_zero_logo() {
        let rom = build_homebrew_rom();
        assert_eq!(rom.len(), 256);
        assert_eq!(&rom[0x00..0x04], &0xEA00_002E_u32.to_le_bytes());
        assert!(
            rom[0x04..0xA0].iter().all(|&b| b == 0),
            "clean-room header must not contain copyrighted Nintendo logo bytes"
        );
        assert_eq!(&rom[0xA0..0xAC], b"CARTRIDGE_HB");
        assert_eq!(&rom[0xAC..0xB0], b"CHB0");
        assert_eq!(&rom[0xB0..0xB2], b"00");
        assert_eq!(rom[0xB2], 0x96);
        assert_eq!(rom[0xBC], 0x00);
        assert_eq!(rom[0xBD], compute_header_checksum(&rom));
        assert!(verify_header_checksum(&rom));
    }

    #[test]
    fn verify_header_checksum_rejects_corrupted_or_truncated_rom() {
        let mut rom = build_homebrew_rom();
        assert!(!verify_header_checksum(&rom[..0xBF]));
        rom[0xA0] ^= 0x01;
        assert!(!verify_header_checksum(&rom));
        let mut rom2 = build_homebrew_rom();
        rom2[0xBD] ^= 0x01;
        assert!(!verify_header_checksum(&rom2));
    }

    #[test]
    fn build_homebrew_rom_is_deterministic_and_matches_known_sha256() {
        let rom_a = build_homebrew_rom();
        let rom_b = build_homebrew_rom();
        assert_eq!(rom_a, rom_b);
        let hash = rom_sha256_hex(&rom_a);
        assert_eq!(hash.len(), 64);
        assert_eq!(hash, EXPECTED_SHA256);
    }

    #[test]
    fn emitted_instructions_match_mode3_key_a_loop() {
        let rom = build_homebrew_rom();
        let expected_words: [u32; 16] = [
            0xE3A0_0301, // mov r0, #0x04000000 (DISPCNT)
            0xE3A0_1B01, // mov r1, #0x0400 (BG2 enable)
            0xE381_1003, // orr r1, r1, #0x03 (Mode 3)
            0xE1C0_10B0, // strh r1, [r0]
            0xE280_2E13, // add r2, r0, #0x0130 (KEYINPUT)
            0xE3A0_4406, // mov r4, #0x06000000 (VRAM)
            0xE1D2_30B0, // ldrh r3, [r2]
            0xE313_0001, // tst r3, #0x01 (KEY_A active-low)
            0x03A0_6E3E, // moveq r6, #0x03E0 (green if pressed)
            0x13A0_601F, // movne r6, #0x001F (red if released)
            0xE1A0_7004, // mov r7, r4
            0xE3A0_5C96, // mov r5, #0x9600 (38400 pixels)
            0xE0C7_60B2, // strh r6, [r7], #2
            0xE255_5001, // subs r5, r5, #1
            0x1AFF_FFFC, // bne fill_loop
            0xEAFF_FFF5, // b loop_frame
        ];
        assert_eq!(rom.len(), HEADER_SIZE + expected_words.len() * 4);
        for (idx, word) in expected_words.iter().enumerate() {
            let offset = HEADER_SIZE + idx * 4;
            assert_eq!(&rom[offset..offset + 4], &word.to_le_bytes());
        }
    }

    #[test]
    fn write_homebrew_rom_to_writes_exact_bytes() {
        let dir = std::env::temp_dir().join(format!("cartridge_crt016_{}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp dir");
        let out_path = dir.join("nested").join("homebrew_test.gba");

        let written = write_homebrew_rom_to(&out_path).expect("write homebrew rom");
        assert_eq!(written, out_path);
        let bytes = fs::read(&out_path).expect("read written rom");
        assert_eq!(bytes, build_homebrew_rom());

        fs::remove_dir_all(&dir).expect("cleanup temp dir");
    }
}
