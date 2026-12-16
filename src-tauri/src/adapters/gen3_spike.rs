use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fmt::{self, Write};

pub const GBA_ROM_BASE_ADDR: u32 = 0x0800_0000;
pub const GBA_ROM_MAX_SIZE: u32 = 0x0200_0000;
pub const EMERALD_EN_1_0_TOML: &str = include_str!("../../profiles/pokemon-emerald-en-1.0.toml");
const PUNCT: &[(char, u8)] = &[
    (' ', 0x00),
    ('!', 0xAB),
    ('?', 0xAC),
    ('.', 0xAD),
    ('-', 0xAE),
];

#[derive(Debug, Clone, Deserialize)]
pub struct Gen3Profile {
    pub id: String,
    pub game_code: String,
    pub base_sha256: String,
    pub signatures: Signatures,
    pub tables: Tables,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Signatures {
    pub rom_size: usize,
    pub checks: Vec<SignatureCheck>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SignatureCheck {
    pub name: String,
    pub offset: usize,
    pub expected_hex: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Tables {
    pub trainers: TableDescriptor,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TableDescriptor {
    pub offset: usize,
    pub record_size: usize,
    pub count: usize,
    pub fields: Vec<FieldDescriptor>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    U8,
    Gen3Text,
    GbaPtr,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FieldDescriptor {
    pub name: String,
    pub kind: FieldKind,
    pub offset: usize,
    pub length: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdapterMode {
    Gen3 { profile_id: String },
    Layer1Generic { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainerRecord {
    pub index: usize,
    pub trainer_class: u8,
    pub trainer_name: String,
    pub party_size: u8,
    pub party_ptr: u32,
}

#[derive(Debug, Clone, Default)]
pub struct TrainerEdit {
    pub trainer_class: Option<u8>,
    pub trainer_name: Option<String>,
    pub party_size: Option<u8>,
    pub party_ptr: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gen3Error {
    ProfileParse(String),
    DowngradedToGeneric(String),
    OutOfBounds(String),
    InvalidTextChar(char),
    TextTooLong { max_chars: usize, actual: usize },
    InvalidGbaPointer(u32),
}

impl fmt::Display for Gen3Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Gen3Error {}

pub fn load_profile(toml_str: &str) -> Result<Gen3Profile, Gen3Error> {
    let p: Gen3Profile =
        toml::from_str(toml_str).map_err(|e| Gen3Error::ProfileParse(e.to_string()))?;
    for c in &p.signatures.checks {
        decode_hex(&c.expected_hex)?;
    }
    Ok(p)
}

fn decode_hex(hex: &str) -> Result<Vec<u8>, Gen3Error> {
    if !hex.len().is_multiple_of(2) {
        return Err(Gen3Error::ProfileParse(format!("odd hex: {hex}")));
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| Gen3Error::ProfileParse(hex.into()))
        })
        .collect()
}

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

pub fn compute_gba_header_checksum(rom: &[u8]) -> Result<u8, Gen3Error> {
    if rom.len() < 0xC0 {
        return Err(Gen3Error::OutOfBounds("ROM < 192-byte header".into()));
    }
    let sum = rom[0xA0..=0xBC].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    Ok(0u8.wrapping_sub(sum.wrapping_add(0x19)))
}

pub fn verify_gba_header_checksum(rom: &[u8]) -> bool {
    compute_gba_header_checksum(rom).is_ok_and(|c| rom[0xBD] == c)
}

pub fn encode_gen3_text(text: &str, field_len: usize) -> Result<Vec<u8>, Gen3Error> {
    let (max_chars, actual) = (field_len.saturating_sub(1), text.chars().count());
    if field_len == 0 || actual > max_chars {
        return Err(Gen3Error::TextTooLong { max_chars, actual });
    }
    let mut out = vec![0x00u8; field_len];
    for (i, ch) in text.chars().enumerate() {
        out[i] = match ch {
            '0'..='9' => 0xA1 + (ch as u8 - b'0'),
            'A'..='Z' => 0xBB + (ch as u8 - b'A'),
            'a'..='z' => 0xD5 + (ch as u8 - b'a'),
            c => PUNCT
                .iter()
                .find_map(|&(pc, b)| (pc == c).then_some(b))
                .ok_or(Gen3Error::InvalidTextChar(c))?,
        };
    }
    out[actual] = 0xFF;
    Ok(out)
}

pub fn decode_gen3_text(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take_while(|&&b| b != 0xFF)
        .filter_map(|&b| match b {
            0xA1..=0xAA => Some((b'0' + (b - 0xA1)) as char),
            0xBB..=0xD4 => Some((b'A' + (b - 0xBB)) as char),
            0xD5..=0xEE => Some((b'a' + (b - 0xD5)) as char),
            _ => PUNCT.iter().find_map(|&(c, pb)| (pb == b).then_some(c)),
        })
        .collect()
}

pub fn verify_rom_against_profile(rom: &[u8], profile: &Gen3Profile) -> AdapterMode {
    let fail = |r: &str| AdapterMode::Layer1Generic { reason: r.into() };
    if rom.len() != profile.signatures.rom_size || rom.len() < 0xC0 {
        return fail("ROM size mismatch");
    }
    if &rom[0xAC..0xB0] != profile.game_code.as_bytes() {
        return fail("game code mismatch");
    }
    if !sha256_hex(rom).eq_ignore_ascii_case(&profile.base_sha256) {
        return fail("base ROM SHA-256 mismatch");
    }
    for c in &profile.signatures.checks {
        let Ok(exp) = decode_hex(&c.expected_hex) else {
            return fail("invalid signature hex");
        };
        let end = c.offset.checked_add(exp.len());
        if end.is_none_or(|e| e > rom.len()) || &rom[c.offset..end.unwrap()] != exp.as_slice() {
            return fail("signature mismatch");
        }
    }
    let t = &profile.tables.trainers;
    let end = t
        .record_size
        .checked_mul(t.count)
        .and_then(|n| t.offset.checked_add(n));
    if end.is_none_or(|e| e > rom.len()) {
        return fail("trainer table exceeds ROM bounds");
    }
    AdapterMode::Gen3 {
        profile_id: profile.id.clone(),
    }
}

fn span(t: &TableDescriptor, name: &str, kind: FieldKind) -> Result<(usize, usize), Gen3Error> {
    let f = t.fields.iter().find(|f| f.name == name && f.kind == kind);
    let f = f.ok_or_else(|| Gen3Error::ProfileParse(name.into()))?;
    let end = f
        .offset
        .checked_add(f.length)
        .filter(|&e| e <= t.record_size);
    end.map(|e| (f.offset, e))
        .ok_or_else(|| Gen3Error::OutOfBounds(name.into()))
}

fn rec_span(rom_len: usize, t: &TableDescriptor, idx: usize) -> Result<(usize, usize), Gen3Error> {
    let s = (idx < t.count)
        .then(|| t.offset.checked_add(idx * t.record_size))
        .flatten();
    let e = s
        .and_then(|o| o.checked_add(t.record_size))
        .filter(|&e| e <= rom_len);
    match (s, e) {
        (Some(s), Some(e)) => Ok((s, e)),
        _ => Err(Gen3Error::OutOfBounds(format!("trainer {idx}"))),
    }
}

pub fn read_trainer(rom: &[u8], p: &Gen3Profile, idx: usize) -> Result<TrainerRecord, Gen3Error> {
    let t = &p.tables.trainers;
    let (s, e) = rec_span(rom.len(), t, idx)?;
    let rec = &rom[s..e];
    let (c0, _) = span(t, "trainer_class", FieldKind::U8)?;
    let (n0, n1) = span(t, "trainer_name", FieldKind::Gen3Text)?;
    let (s0, _) = span(t, "party_size", FieldKind::U8)?;
    let (p0, p1) = span(t, "party_ptr", FieldKind::GbaPtr)?;
    let ptr: [u8; 4] = rec[p0..p1]
        .try_into()
        .map_err(|_| Gen3Error::OutOfBounds("ptr".into()))?;
    Ok(TrainerRecord {
        index: idx,
        trainer_class: rec[c0],
        trainer_name: decode_gen3_text(&rec[n0..n1]),
        party_size: rec[s0],
        party_ptr: u32::from_le_bytes(ptr),
    })
}

pub fn stage_trainer_edit(
    base: &[u8],
    p: &Gen3Profile,
    idx: usize,
    edit: &TrainerEdit,
) -> Result<Vec<u8>, Gen3Error> {
    if let AdapterMode::Layer1Generic { reason } = verify_rom_against_profile(base, p) {
        return Err(Gen3Error::DowngradedToGeneric(reason));
    }
    let t = &p.tables.trainers;
    let (s, e) = rec_span(base.len(), t, idx)?;
    let mut staged = base.to_vec();
    let rec = &mut staged[s..e];
    if let Some(c) = edit.trainer_class {
        rec[span(t, "trainer_class", FieldKind::U8)?.0] = c;
    }
    if let Some(ref n) = edit.trainer_name {
        let (o0, o1) = span(t, "trainer_name", FieldKind::Gen3Text)?;
        rec[o0..o1].copy_from_slice(&encode_gen3_text(n, o1 - o0)?);
    }
    if let Some(sz) = edit.party_size {
        rec[span(t, "party_size", FieldKind::U8)?.0] = sz;
    }
    if let Some(ptr) = edit.party_ptr {
        let max = GBA_ROM_BASE_ADDR + (base.len() as u32).min(GBA_ROM_MAX_SIZE);
        if !(GBA_ROM_BASE_ADDR..max).contains(&ptr) {
            return Err(Gen3Error::InvalidGbaPointer(ptr));
        }
        let (o0, o1) = span(t, "party_ptr", FieldKind::GbaPtr)?;
        rec[o0..o1].copy_from_slice(&ptr.to_le_bytes());
    }
    staged[0xBD] = compute_gba_header_checksum(&staged)?;
    Ok(staged)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Vec<u8>, Gen3Profile) {
        let mut rom = vec![0u8; 0x1000];
        rom[0xA0..0xB3].copy_from_slice(b"POKEMON EMERBPEE01\x96");
        rom[0xBD] = compute_gba_header_checksum(&rom).unwrap();
        rom[0x0200..0x0204].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        rom[0x0401] = 0x15;
        rom[0x0404..0x0408].copy_from_slice(&[0xC7, 0xBB, 0xD3, 0xFF]); // "MAY"
        rom[0x0420] = 3;
        rom[0x0424..0x0428].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x0800).to_le_bytes());
        let mut p = load_profile(EMERALD_EN_1_0_TOML).unwrap();
        (p.id, p.base_sha256, p.signatures.rom_size) =
            ("synthetic".into(), sha256_hex(&rom), rom.len());
        p.signatures.checks[2] = SignatureCheck {
            name: "s".into(),
            offset: 0x0200,
            expected_hex: "DEADBEEF".into(),
        };
        (p.tables.trainers.offset, p.tables.trainers.count) = (0x0400, 2);
        (rom, p)
    }

    #[test]
    fn loads_emerald_profile_and_codec() {
        let p = load_profile(EMERALD_EN_1_0_TOML).unwrap();
        assert_eq!(
            (&p.id[..], &p.game_code[..]),
            ("pokemon-emerald-en-1.0", "BPEE")
        );
        assert_eq!((p.base_sha256.len(), p.tables.trainers.count), (64, 855));
        let enc = encode_gen3_text("Brendan 1!", 12).unwrap();
        assert_eq!(decode_gen3_text(&enc), "Brendan 1!");
        assert!(encode_gen3_text("ABCDEFGHIJKL", 12).is_err());
        let bad = encode_gen3_text("Bad@Name", 12);
        assert_eq!(bad, Err(Gen3Error::InvalidTextChar('@')));
    }

    #[test]
    fn staged_trainer_edit_and_bounds() {
        let (base, p) = fixture();
        let snap = base.clone();
        let mode = verify_rom_against_profile(&base, &p);
        assert!(matches!(mode, AdapterMode::Gen3 { .. }));
        assert_eq!(read_trainer(&base, &p, 0).unwrap().trainer_name, "MAY");
        let edit = TrainerEdit {
            trainer_class: Some(0x22),
            trainer_name: Some("STEVEN".into()),
            party_size: Some(6),
            party_ptr: Some(GBA_ROM_BASE_ADDR + 0x0900),
        };
        let staged = stage_trainer_edit(&base, &p, 0, &edit).unwrap();
        assert_eq!(base, snap);
        assert!(verify_gba_header_checksum(&staged));
        let a = read_trainer(&staged, &p, 0).unwrap();
        assert_eq!(
            (a.trainer_name.as_str(), a.trainer_class, a.party_size),
            ("STEVEN", 0x22, 6)
        );
        assert_eq!(a.party_ptr, GBA_ROM_BASE_ADDR + 0x0900);
        assert!(read_trainer(&base, &p, 2).is_err());
        let bad = TrainerEdit {
            party_ptr: Some(0x0200_0000),
            ..Default::default()
        };
        assert_eq!(
            stage_trainer_edit(&base, &p, 0, &bad),
            Err(Gen3Error::InvalidGbaPointer(0x0200_0000))
        );
    }

    #[test]
    fn downgrades_to_generic_on_signature_or_sha256_mismatch() {
        let (mut rep, p) = fixture();
        rep[0x0200] ^= 0xFF;
        let m1 = verify_rom_against_profile(&rep, &p);
        assert!(matches!(m1, AdapterMode::Layer1Generic { .. }));
        let edit = TrainerEdit {
            trainer_name: Some("ROXANNE".into()),
            ..Default::default()
        };
        let res = stage_trainer_edit(&rep, &p, 0, &edit);
        assert!(matches!(res, Err(Gen3Error::DowngradedToGeneric(_))));
        let (mut mod_rom, _) = fixture();
        mod_rom[0x0F00] ^= 0x01;
        let m2 = verify_rom_against_profile(&mod_rom, &p);
        assert!(matches!(m2, AdapterMode::Layer1Generic { .. }));
    }
}
