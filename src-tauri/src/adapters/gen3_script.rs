//! Declarative Gen 3 event-script (XSE) bytecode disassembler and ScriptIr compiler.

use std::collections::{BTreeMap, VecDeque};

use crate::adapters::gba_platform::{
    decode_gba_rom_ptr, encode_gba_rom_ptr, AllocationSession, FreeSpaceError,
    DEFAULT_FREE_SPACE_ALIGN,
};
use crate::sdk::{
    validate_script_program, AuthoringDiagnostic, BranchCondition, BytePatch, DiagnosticSeverity,
    Direction, MovementStep, ScriptBlock, ScriptOp, ScriptParamDescriptor, ScriptParamType,
    ScriptProgram, ScriptVerbDescriptor,
};

pub const DEFAULT_MAX_SCRIPT_OPS: usize = 512;
pub const DEFAULT_MAX_SCRIPT_DEPTH: usize = 32;
pub const DEFAULT_MSGBOX_CALLSTD: u8 = 0x06;
pub const DEFAULT_MAX_GEN3_SPECIES_ID: u16 = 411;
pub const DEFAULT_MAX_GEN3_TRAINER_ID: u16 = 854;
pub const GEN3_TEXT_TERMINATOR: u8 = 0xFF;
pub const GEN3_MOVEMENT_TERMINATOR: u8 = 0xFE;

pub(crate) const MAX_GEN3_TEXT_BYTES: usize = 1024;
pub(crate) const MAX_MOVEMENT_BYTES: usize = 256;

// Core Gen 3 XSE opcodes.
const OP_END: u8 = 0x02;
const OP_RETURN: u8 = 0x03;
pub(crate) const OP_CALL: u8 = 0x04;
pub(crate) const OP_GOTO: u8 = 0x05;
pub(crate) const OP_GOTO_IF: u8 = 0x06;
pub(crate) const OP_CALL_IF: u8 = 0x07;
const OP_CALLSTD: u8 = 0x09;
pub(crate) const OP_LOADPOINTER: u8 = 0x0F;
const OP_COMPARE: u8 = 0x21;
const OP_SETFLAG: u8 = 0x29;
const OP_CLEARFLAG: u8 = 0x2A;
const OP_CHECKFLAG: u8 = 0x2B;
const OP_WARP: u8 = 0x39;
pub(crate) const OP_APPLYMOVEMENT: u8 = 0x4F;
const OP_WAITMOVEMENT: u8 = 0x51;
const OP_FACEPLAYER: u8 = 0x5A;
pub(crate) const OP_TRAINERBATTLE: u8 = 0x5C;
const OP_LOCK: u8 = 0x6A;
const OP_RELEASE: u8 = 0x6C;
const OP_SETWILDBATTLE: u8 = 0xB6;
const OP_DOWILDBATTLE: u8 = 0xB7;

// Gen 3 goto_if condition codes.
const COND_LT: u8 = 0x00;
const COND_EQ: u8 = 0x01;
const COND_GE: u8 = 0x04;
const COND_NE: u8 = 0x05;

// Gen 3 single-tile walk movement bytes (pokeemerald MOVEMENT_ACTION_WALK_SLOW_*).
const MOVE_WALK_DOWN: u8 = 0x08;
const MOVE_WALK_UP: u8 = 0x09;
const MOVE_WALK_LEFT: u8 = 0x0A;
const MOVE_WALK_RIGHT: u8 = 0x0B;

const TRAINER_BATTLE_NO_INTRO: u8 = 0x03;
const WARP_ID_USE_COORDS: u8 = 0xFF;

/// Operand layout kind in the declarative Gen 3 opcode table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpcodeArgKind {
    U8,
    U16,
    U32Ptr,
}

impl OpcodeArgKind {
    pub const fn byte_len(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::U16 => 2,
            Self::U32Ptr => 4,
        }
    }
}

/// Declarative entry in the Gen 3 event-script opcode table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpcodeSpec {
    pub opcode: u8,
    pub mnemonic: &'static str,
    pub args: &'static [OpcodeArgKind],
    pub terminates_block: bool,
}

impl OpcodeSpec {
    pub fn fixed_arg_len(&self) -> usize {
        self.args.iter().map(|a| a.byte_len()).sum()
    }
}

use OpcodeArgKind as A;

/// Declarative Gen 3 XSE opcode specification table (core + common passthrough opcodes).
pub const GEN3_OPCODE_SPECS: &[OpcodeSpec] = &[
    OpcodeSpec {
        opcode: 0x00,
        mnemonic: "nop",
        args: &[],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x01,
        mnemonic: "nop1",
        args: &[],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_END,
        mnemonic: "end",
        args: &[],
        terminates_block: true,
    },
    OpcodeSpec {
        opcode: OP_RETURN,
        mnemonic: "return",
        args: &[],
        terminates_block: true,
    },
    OpcodeSpec {
        opcode: OP_CALL,
        mnemonic: "call",
        args: &[A::U32Ptr],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_GOTO,
        mnemonic: "goto",
        args: &[A::U32Ptr],
        terminates_block: true,
    },
    OpcodeSpec {
        opcode: OP_GOTO_IF,
        mnemonic: "goto_if",
        args: &[A::U8, A::U32Ptr],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_CALL_IF,
        mnemonic: "call_if",
        args: &[A::U8, A::U32Ptr],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_CALLSTD,
        mnemonic: "callstd",
        args: &[A::U8],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_LOADPOINTER,
        mnemonic: "loadpointer",
        args: &[A::U8, A::U32Ptr],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x16,
        mnemonic: "setvar",
        args: &[A::U16, A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x17,
        mnemonic: "addvar",
        args: &[A::U16, A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x18,
        mnemonic: "subvar",
        args: &[A::U16, A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x19,
        mnemonic: "copyvar",
        args: &[A::U16, A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x1A,
        mnemonic: "setorcopyvar",
        args: &[A::U16, A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_COMPARE,
        mnemonic: "compare",
        args: &[A::U16, A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x25,
        mnemonic: "special",
        args: &[A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x28,
        mnemonic: "delay",
        args: &[A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_SETFLAG,
        mnemonic: "setflag",
        args: &[A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_CLEARFLAG,
        mnemonic: "clearflag",
        args: &[A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_CHECKFLAG,
        mnemonic: "checkflag",
        args: &[A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x2F,
        mnemonic: "playse",
        args: &[A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x30,
        mnemonic: "waitse",
        args: &[],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x31,
        mnemonic: "playfanfare",
        args: &[A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x32,
        mnemonic: "waitfanfare",
        args: &[],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x33,
        mnemonic: "playbgm",
        args: &[A::U16, A::U8],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_WARP,
        mnemonic: "warp",
        args: &[A::U8, A::U8, A::U8, A::U16, A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_APPLYMOVEMENT,
        mnemonic: "applymovement",
        args: &[A::U16, A::U32Ptr],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_WAITMOVEMENT,
        mnemonic: "waitmovement",
        args: &[A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_FACEPLAYER,
        mnemonic: "faceplayer",
        args: &[],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x66,
        mnemonic: "waitmessage",
        args: &[],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x68,
        mnemonic: "closemessage",
        args: &[],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_LOCK,
        mnemonic: "lock",
        args: &[],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x6B,
        mnemonic: "releaseall",
        args: &[],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_RELEASE,
        mnemonic: "release",
        args: &[],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x6D,
        mnemonic: "waitbuttonpress",
        args: &[],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: 0x6E,
        mnemonic: "yesnobox",
        args: &[A::U8, A::U8],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_SETWILDBATTLE,
        mnemonic: "setwildbattle",
        args: &[A::U16, A::U8, A::U16],
        terminates_block: false,
    },
    OpcodeSpec {
        opcode: OP_DOWILDBATTLE,
        mnemonic: "dowildbattle",
        args: &[],
        terminates_block: false,
    },
];

/// Looks up a fixed-layout opcode specification from [`GEN3_OPCODE_SPECS`].
pub fn lookup_opcode_spec(opcode: u8) -> Option<&'static OpcodeSpec> {
    GEN3_OPCODE_SPECS.iter().find(|spec| spec.opcode == opcode)
}

/// Returns total argument byte length (including the `kind` byte) for `trainerbattle` (`0x5C`).
const fn trainerbattle_arg_len(kind: u8) -> Option<usize> {
    match kind {
        0 | 5 | 9 => Some(13),
        1 | 2 | 4 | 7 => Some(17),
        3 => Some(9),
        6 | 8 => Some(21),
        _ => None,
    }
}

/// Standard Gen 3 dialogue punctuation and line-control mappings.
const GEN3_PUNCT_TABLE: &[(char, u8)] = &[
    (' ', 0x00),
    ('&', 0x2D),
    ('+', 0x2E),
    ('!', 0xAB),
    ('?', 0xAC),
    ('.', 0xAD),
    ('-', 0xAE),
    ('…', 0xB0),
    ('"', 0xB1),
    ('“', 0xB1),
    ('”', 0xB2),
    ('\'', 0xB4),
    ('’', 0xB4),
    (',', 0xB8),
    ('/', 0xBA),
    (':', 0xF0),
    ('\n', 0xFE),
];

/// Profile-overridable configuration for the Gen 3 script codec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gen3ScriptConfig {
    pub msgbox_callstd: u8,
    pub charset_overrides: Vec<(char, u8)>,
    pub max_ops: usize,
    pub max_depth: usize,
    pub max_species_id: u16,
    pub max_trainer_id: u16,
    /// How many maps each bank has. Left empty, warps aren't checked.
    pub bank_sizes: Vec<usize>,
}

impl Default for Gen3ScriptConfig {
    fn default() -> Self {
        Self {
            msgbox_callstd: DEFAULT_MSGBOX_CALLSTD,
            charset_overrides: Vec::new(),
            max_ops: DEFAULT_MAX_SCRIPT_OPS,
            max_depth: DEFAULT_MAX_SCRIPT_DEPTH,
            max_species_id: DEFAULT_MAX_GEN3_SPECIES_ID,
            max_trainer_id: DEFAULT_MAX_GEN3_TRAINER_ID,
            bank_sizes: Vec::new(),
        }
    }
}

impl Gen3ScriptConfig {
    /// Overrides species and trainer upper bounds from the active profile's table counts.
    pub fn with_entity_bounds(mut self, max_species_id: u16, max_trainer_id: u16) -> Self {
        self.max_species_id = max_species_id;
        self.max_trainer_id = max_trainer_id;
        self
    }

    fn check_map(&self, bank: u8, map: u8, path: String) -> Result<(), Box<AuthoringDiagnostic>> {
        let maps = self.bank_sizes.get(usize::from(bank)).copied();
        if self.bank_sizes.is_empty() || maps.is_some_and(|n| usize::from(map) < n) {
            return Ok(());
        }
        Err(Box::new(diag(
            "INVALID_ENTITY_REF",
            Some(path),
            format!("there is no map {bank}:{map} to warp to"),
            BTreeMap::from([("map".to_string(), format!("{bank}:{map}"))]),
            "Use a map from entity_search with schema_id 'maps'.",
        )))
    }
}

/// Output of compiling a [`ScriptProgram`] into Gen 3 ROM free space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledScript {
    pub entry_offset: usize,
    pub entry_ptr: u32,
    pub total_bytes: usize,
    pub patches: Vec<BytePatch>,
}

fn diag(
    code: &str,
    field_path: Option<String>,
    message: String,
    constraints: BTreeMap<String, String>,
    suggested_fix: impl Into<String>,
) -> AuthoringDiagnostic {
    AuthoringDiagnostic {
        code: code.to_string(),
        severity: DiagnosticSeverity::Error,
        resource_ref: None,
        field_path,
        message,
        constraints,
        suggested_fix: Some(suggested_fix.into()),
    }
}

fn param(name: &str, param_type: ScriptParamType, description: &str) -> ScriptParamDescriptor {
    ScriptParamDescriptor {
        name: name.to_string(),
        param_type,
        required: true,
        description: Some(description.to_string()),
    }
}

fn verb(name: &str, summary: &str, params: Vec<ScriptParamDescriptor>) -> ScriptVerbDescriptor {
    ScriptVerbDescriptor {
        name: name.to_string(),
        summary: summary.to_string(),
        params,
        available: true,
    }
}

/// Declarative Gen 3 script verbs advertised by [`crate::adapters::gen3_engine::Gen3Adapter`].
pub fn gen3_script_verbs() -> Vec<ScriptVerbDescriptor> {
    vec![
        verb("lock_player", "Freeze player and NPC movement (XSE lock)", Vec::new()),
        verb("release_player", "Resume normal overworld movement (XSE release)", Vec::new()),
        verb("face_player", "Turn the interacting NPC toward the player (XSE faceplayer)", Vec::new()),
        verb(
            "message",
            "Display a Gen 3 dialogue box (XSE loadpointer + callstd)",
            vec![param("text", ScriptParamType::Text, "Dialogue text encoded in Gen 3 charset")],
        ),
        verb(
            "set_flag",
            "Set a Gen 3 event flag (XSE setflag)",
            vec![param("flag", ScriptParamType::Flag, "Flag ID (e.g. flags:0x0800)")],
        ),
        verb(
            "clear_flag",
            "Clear a Gen 3 event flag (XSE clearflag)",
            vec![param("flag", ScriptParamType::Flag, "Flag ID (e.g. flags:0x0800)")],
        ),
        verb(
            "branch_if",
            "Branch to a block on a flag or variable comparison (XSE checkflag/compare + goto_if)",
            vec![param("target", ScriptParamType::Label, "Target script block label")],
        ),
        verb(
            "jump",
            "Unconditionally jump to another script block (XSE goto)",
            vec![param("target", ScriptParamType::Label, "Target script block label")],
        ),
        verb(
            "call",
            "Call another script block as a subroutine (XSE call)",
            vec![param("target", ScriptParamType::Label, "Target subroutine block label")],
        ),
        verb("return", "Return from a subroutine call (XSE return)", Vec::new()),
        verb("end", "Terminate script execution (XSE end)", Vec::new()),
        verb(
            "move_actor",
            "Apply directional walk steps and wait for completion (XSE applymovement + waitmovement)",
            vec![param(
                "actor",
                ScriptParamType::EntityRef {
                    target_schema: "map_events".to_string(),
                },
                "A person's record id or $ref, or a local_id on the map where the script runs (e.g. actors:1)",
            )],
        ),
        verb(
            "warp",
            "Warp the player to a map coordinate (XSE warp)",
            vec![
                param(
                    "map_ref",
                    ScriptParamType::EntityRef {
                        target_schema: "maps".to_string(),
                    },
                    "Map reference (maps:<bank>:<map>)",
                ),
                param("x", ScriptParamType::Int, "Destination X tile"),
                param("y", ScriptParamType::Int, "Destination Y tile"),
            ],
        ),
        verb(
            "start_trainer_battle",
            "Start a Gen 3 trainer battle (XSE trainerbattle)",
            vec![param(
                "trainer_ref",
                ScriptParamType::EntityRef {
                    target_schema: "trainers".to_string(),
                },
                "Trainer reference (e.g. trainers:42)",
            )],
        ),
        verb(
            "start_wild_encounter",
            "Start a wild battle (XSE setwildbattle + dowildbattle)",
            vec![
                param(
                    "species_ref",
                    ScriptParamType::EntityRef {
                        target_schema: "species".to_string(),
                    },
                    "Species reference (e.g. species:1)",
                ),
                param("level", ScriptParamType::Int, "Wild level (1..=100)"),
            ],
        ),
    ]
}

fn encode_gen3_char(ch: char, config: &Gen3ScriptConfig) -> Option<u8> {
    if let Some(&(_, byte)) = config.charset_overrides.iter().find(|&&(c, _)| c == ch) {
        return Some(byte);
    }
    match ch {
        '0'..='9' => Some(0xA1 + (ch as u8 - b'0')),
        'A'..='Z' => Some(0xBB + (ch as u8 - b'A')),
        'a'..='z' => Some(0xD5 + (ch as u8 - b'a')),
        other => GEN3_PUNCT_TABLE
            .iter()
            .find_map(|&(c, b)| (c == other).then_some(b)),
    }
}

fn decode_gen3_byte(byte: u8, config: &Gen3ScriptConfig) -> Option<char> {
    if let Some(&(ch, _)) = config.charset_overrides.iter().find(|&&(_, b)| b == byte) {
        return Some(ch);
    }
    match byte {
        0xA1..=0xAA => Some((b'0' + (byte - 0xA1)) as char),
        0xBB..=0xD4 => Some((b'A' + (byte - 0xBB)) as char),
        0xD5..=0xEE => Some((b'a' + (byte - 0xD5)) as char),
        other => GEN3_PUNCT_TABLE
            .iter()
            .find_map(|&(c, b)| (b == other).then_some(c)),
    }
}

/// Encodes a UTF-8 string into `0xFF`-terminated Gen 3 dialogue bytes.
pub fn encode_gen3_script_text(
    text: &str,
    config: &Gen3ScriptConfig,
    field_path: Option<&str>,
) -> Result<Vec<u8>, Box<AuthoringDiagnostic>> {
    let char_count = text.chars().count();
    let max_chars = MAX_GEN3_TEXT_BYTES.saturating_sub(1);
    if char_count > max_chars {
        let mut constraints = BTreeMap::new();
        constraints.insert("max_bytes".to_string(), MAX_GEN3_TEXT_BYTES.to_string());
        constraints.insert("max_chars".to_string(), max_chars.to_string());
        constraints.insert("actual_chars".to_string(), char_count.to_string());
        return Err(Box::new(diag(
            "SCRIPT_TEXT_TOO_LONG",
            field_path.map(str::to_string),
            format!(
                "Gen 3 text has {char_count} characters, exceeding the {max_chars}-character ({MAX_GEN3_TEXT_BYTES}-byte with 0xFF terminator) limit"
            ),
            constraints,
            format!("Shorten the dialogue text to at most {max_chars} characters or split it into multiple Message ops."),
        )));
    }
    let mut out = Vec::with_capacity(char_count.saturating_add(1));
    for (idx, ch) in text.chars().enumerate() {
        let Some(byte) = encode_gen3_char(ch, config) else {
            let mut constraints = BTreeMap::new();
            constraints.insert("char".to_string(), ch.to_string());
            constraints.insert("codepoint".to_string(), format!("U+{:04X}", ch as u32));
            constraints.insert("index".to_string(), idx.to_string());
            return Err(Box::new(diag(
                "UNENCODABLE_TEXT_CHAR",
                field_path.map(str::to_string),
                format!(
                    "character '{ch}' (U+{:04X}) at index {idx} cannot be encoded in Gen 3 text",
                    ch as u32
                ),
                constraints,
                format!(
                    "Remove or replace '{ch}' with a supported Gen 3 ASCII/punctuation character."
                ),
            )));
        };
        out.push(byte);
    }
    out.push(GEN3_TEXT_TERMINATOR);
    Ok(out)
}

/// Decodes a `0xFF`-terminated Gen 3 dialogue string starting at `offset` in `rom`.
pub fn decode_gen3_script_text(
    rom: &[u8],
    offset: usize,
    config: &Gen3ScriptConfig,
) -> Result<String, Box<AuthoringDiagnostic>> {
    if offset >= rom.len() {
        return Err(Box::new(diag(
            "INVALID_SCRIPT_POINTER",
            None,
            format!(
                "text offset 0x{offset:X} is out of ROM bounds ({} bytes)",
                rom.len()
            ),
            BTreeMap::from([("offset".to_string(), format!("0x{offset:X}"))]),
            "Point the message to an in-bounds Gen 3 text offset.",
        )));
    }
    let mut out = String::new();
    for step in 0..MAX_GEN3_TEXT_BYTES {
        let Some(pos) = offset.checked_add(step) else {
            break;
        };
        let Some(&byte) = rom.get(pos) else {
            break;
        };
        if byte == GEN3_TEXT_TERMINATOR {
            return Ok(out);
        }
        let Some(ch) = decode_gen3_byte(byte, config) else {
            return Err(Box::new(diag(
                "UNDECODABLE_TEXT_BYTE",
                None,
                format!("unrecognized Gen 3 text byte 0x{byte:02X} at 0x{pos:X}"),
                BTreeMap::from([
                    ("byte".to_string(), format!("0x{byte:02X}")),
                    ("offset".to_string(), format!("0x{pos:X}")),
                ]),
                "Add a profile charset override for this byte or keep the command as RawOp.",
            )));
        };
        out.push(ch);
    }
    Err(Box::new(diag(
        "UNTERMINATED_GEN3_TEXT",
        None,
        format!(
            "Gen 3 text at 0x{offset:X} has no 0xFF terminator within {MAX_GEN3_TEXT_BYTES} bytes"
        ),
        BTreeMap::from([
            ("offset".to_string(), format!("0x{offset:X}")),
            ("max_bytes".to_string(), MAX_GEN3_TEXT_BYTES.to_string()),
        ]),
        "Terminate the Gen 3 text payload with 0xFF.",
    )))
}

// --- Checked little-endian ROM readers ---

fn read_u8(slice: &[u8], offset: usize) -> Option<u8> {
    slice.get(offset).copied()
}

fn read_u16_le(slice: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let bytes: [u8; 2] = slice.get(offset..end)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes))
}

pub(crate) fn read_u32_le(slice: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let bytes: [u8; 4] = slice.get(offset..end)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn read_slice(rom: &[u8], offset: usize, len: usize) -> Option<&[u8]> {
    let end = offset.checked_add(len)?;
    rom.get(offset..end)
}

fn resolve_rom_ptr(rom: &[u8], ptr: u32, site: usize) -> Result<usize, Box<AuthoringDiagnostic>> {
    let Some(offset) = decode_gba_rom_ptr(ptr).filter(|&off| off < rom.len()) else {
        return Err(Box::new(diag(
            "INVALID_SCRIPT_POINTER",
            None,
            format!(
                "script at 0x{site:X} references invalid GBA ROM pointer 0x{ptr:08X} (ROM size {} bytes)",
                rom.len()
            ),
            BTreeMap::from([
                ("site".to_string(), format!("0x{site:X}")),
                ("pointer".to_string(), format!("0x{ptr:08X}")),
            ]),
            "Use a valid 0x08000000-based pointer within ROM bounds.",
        )));
    };
    Ok(offset)
}

fn truncated_diag(offset: usize, opcode: u8, needed: usize) -> AuthoringDiagnostic {
    diag(
        "TRUNCATED_SCRIPT_STREAM",
        None,
        format!(
            "script stream truncated at 0x{offset:X} while reading opcode 0x{opcode:02X} ({needed} operand bytes)"
        ),
        BTreeMap::from([
            ("offset".to_string(), format!("0x{offset:X}")),
            ("opcode".to_string(), format!("0x{opcode:02X}")),
            ("needed_bytes".to_string(), needed.to_string()),
        ]),
        "Ensure every script block ends with end, return, or goto and all operands fit inside the ROM.",
    )
}

fn decode_movement_steps(rom: &[u8], offset: usize) -> Option<Vec<MovementStep>> {
    let mut steps: Vec<MovementStep> = Vec::new();
    for step in 0..MAX_MOVEMENT_BYTES {
        let pos = offset.checked_add(step)?;
        let byte = *rom.get(pos)?;
        if byte == GEN3_MOVEMENT_TERMINATOR {
            return Some(steps);
        }
        let dir = match byte {
            MOVE_WALK_DOWN => Direction::Down,
            MOVE_WALK_UP => Direction::Up,
            MOVE_WALK_LEFT => Direction::Left,
            MOVE_WALK_RIGHT => Direction::Right,
            _ => return None,
        };
        if let Some(last) = steps.last_mut().filter(|s| s.direction == dir) {
            last.count = last.count.checked_add(1)?;
        } else {
            steps.push(MovementStep {
                direction: dir,
                count: 1,
            });
        }
    }
    None
}

fn encode_direction_byte(dir: Direction) -> u8 {
    match dir {
        Direction::Down => MOVE_WALK_DOWN,
        Direction::Up => MOVE_WALK_UP,
        Direction::Left => MOVE_WALK_LEFT,
        Direction::Right => MOVE_WALK_RIGHT,
    }
}

/// The command at `at`, its values and where the next one is. `None` if its size isn't known.
pub(crate) fn instruction_at(rom: &[u8], at: usize) -> Option<(u8, &[u8], usize)> {
    let opcode = *rom.get(at)?;
    let args = at.checked_add(1)?;
    let len = match opcode {
        OP_TRAINERBATTLE => trainerbattle_arg_len(*rom.get(args)?)?,
        _ => lookup_opcode_spec(opcode)?.fixed_arg_len(),
    };
    let next = args.checked_add(len)?;
    Some((opcode, rom.get(args..next)?, next))
}

fn read_instruction(
    rom: &[u8],
    cursor: usize,
) -> Result<(u8, Vec<u8>, usize), Box<AuthoringDiagnostic>> {
    let Some(opcode) = read_u8(rom, cursor) else {
        return Err(Box::new(truncated_diag(cursor, 0, 1)));
    };
    let arg_start = cursor
        .checked_add(1)
        .ok_or_else(|| Box::new(truncated_diag(cursor, opcode, 1)))?;
    if opcode == OP_TRAINERBATTLE {
        let Some(kind) = read_u8(rom, arg_start) else {
            return Err(Box::new(truncated_diag(cursor, opcode, 1)));
        };
        let Some(arg_len) = trainerbattle_arg_len(kind) else {
            return Err(Box::new(diag(
                "UNSUPPORTED_TRAINERBATTLE_KIND",
                None,
                format!("unsupported trainerbattle kind 0x{kind:02X} at 0x{cursor:X}"),
                BTreeMap::from([
                    ("offset".to_string(), format!("0x{cursor:X}")),
                    ("kind".to_string(), format!("0x{kind:02X}")),
                ]),
                "Only verified Gen 3 trainerbattle kinds (0..=9) can be disassembled safely.",
            )));
        };
        let Some(args) = read_slice(rom, arg_start, arg_len) else {
            return Err(Box::new(truncated_diag(cursor, opcode, arg_len)));
        };
        let next = arg_start
            .checked_add(arg_len)
            .ok_or_else(|| Box::new(truncated_diag(cursor, opcode, arg_len)))?;
        return Ok((opcode, args.to_vec(), next));
    }
    if let Some(spec) = lookup_opcode_spec(opcode) {
        let arg_len = spec.fixed_arg_len();
        let Some(args) = read_slice(rom, arg_start, arg_len) else {
            return Err(Box::new(truncated_diag(cursor, opcode, arg_len)));
        };
        let next = arg_start
            .checked_add(arg_len)
            .ok_or_else(|| Box::new(truncated_diag(cursor, opcode, arg_len)))?;
        Ok((opcode, args.to_vec(), next))
    } else {
        // Never guess operand width for opcodes absent from the declarative table.
        Err(Box::new(diag(
            "UNKNOWN_SCRIPT_OPCODE",
            None,
            format!("unknown Gen 3 script opcode 0x{opcode:02X} at 0x{cursor:X}"),
            BTreeMap::from([
                ("offset".to_string(), format!("0x{cursor:X}")),
                ("opcode".to_string(), format!("0x{opcode:02X}")),
            ]),
            "Add a verified operand-width spec to GEN3_OPCODE_SPECS before disassembling this script.",
        )))
    }
}

fn ensure_label(
    target_offset: usize,
    next_depth: usize,
    max_depth: usize,
    labels: &mut BTreeMap<usize, String>,
    queue: &mut VecDeque<(usize, usize)>,
) -> Result<String, Box<AuthoringDiagnostic>> {
    if let Some(existing) = labels.get(&target_offset) {
        return Ok(existing.clone());
    }
    if next_depth > max_depth {
        return Err(Box::new(diag(
            "SCRIPT_DEPTH_LIMIT_EXCEEDED",
            None,
            format!("script call/jump depth exceeded limit of {max_depth} at 0x{target_offset:X}"),
            BTreeMap::from([
                ("max_depth".to_string(), max_depth.to_string()),
                ("offset".to_string(), format!("0x{target_offset:X}")),
            ]),
            "Reduce nested call/jump depth or raise Gen3ScriptConfig::max_depth.",
        )));
    }
    let label = format!("block_{target_offset:06x}");
    labels.insert(target_offset, label.clone());
    queue.push_back((target_offset, next_depth));
    Ok(label)
}

fn resolve_branch_target(
    rom: &[u8],
    ptr: u32,
    site: usize,
    depth: usize,
    max_depth: usize,
    labels: &mut BTreeMap<usize, String>,
    queue: &mut VecDeque<(usize, usize)>,
) -> Result<String, Vec<AuthoringDiagnostic>> {
    let target_off = resolve_rom_ptr(rom, ptr, site).map_err(|d| vec![*d])?;
    ensure_label(
        target_off,
        depth.saturating_add(1),
        max_depth,
        labels,
        queue,
    )
    .map_err(|d| vec![*d])
}
/// Disassembles a Gen 3 event script at `entry_offset` into a bounded [`ScriptProgram`].
pub fn disassemble_script(
    rom: &[u8],
    entry_offset: usize,
    config: &Gen3ScriptConfig,
) -> Result<ScriptProgram, Vec<AuthoringDiagnostic>> {
    if entry_offset >= rom.len() {
        return Err(vec![diag(
            "SCRIPT_OFFSET_OUT_OF_BOUNDS",
            None,
            format!(
                "script entry offset 0x{entry_offset:X} is out of ROM bounds ({} bytes)",
                rom.len()
            ),
            BTreeMap::from([("entry_offset".to_string(), format!("0x{entry_offset:X}"))]),
            "Provide an in-bounds ROM offset for the event script.",
        )]);
    }

    let mut labels: BTreeMap<usize, String> = BTreeMap::new();
    let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
    labels.insert(entry_offset, "main".to_string());
    queue.push_back((entry_offset, 0));

    let mut blocks = Vec::new();
    let mut total_ops = 0usize;

    while let Some((block_offset, depth)) = queue.pop_front() {
        let block_label = labels
            .get(&block_offset)
            .cloned()
            .unwrap_or_else(|| format!("block_{block_offset:06x}"));
        let mut cursor = block_offset;
        let mut ops = Vec::new();

        loop {
            if total_ops >= config.max_ops {
                return Err(vec![diag(
                    "SCRIPT_OP_LIMIT_EXCEEDED",
                    None,
                    format!(
                        "script exceeded maximum instruction count of {} at 0x{cursor:X}",
                        config.max_ops
                    ),
                    BTreeMap::from([
                        ("max_ops".to_string(), config.max_ops.to_string()),
                        ("offset".to_string(), format!("0x{cursor:X}")),
                    ]),
                    "Check for runaway bytecode or increase Gen3ScriptConfig::max_ops.",
                )]);
            }

            let (opcode, args, next_cursor) =
                read_instruction(rom, cursor).map_err(|d| vec![*d])?;
            total_ops = total_ops.saturating_add(1);

            match opcode {
                OP_END => {
                    ops.push(ScriptOp::End);
                    break;
                }
                OP_RETURN => {
                    ops.push(ScriptOp::Return);
                    break;
                }
                OP_LOCK => {
                    ops.push(ScriptOp::LockPlayer);
                    cursor = next_cursor;
                }
                OP_RELEASE => {
                    ops.push(ScriptOp::ReleasePlayer);
                    cursor = next_cursor;
                }
                OP_FACEPLAYER => {
                    ops.push(ScriptOp::FacePlayer);
                    cursor = next_cursor;
                }
                OP_SETFLAG => {
                    let flag = read_u16_le(&args, 0).unwrap_or(0);
                    ops.push(ScriptOp::SetFlag {
                        flag: format!("flags:0x{flag:04X}"),
                    });
                    cursor = next_cursor;
                }
                OP_CLEARFLAG => {
                    let flag = read_u16_le(&args, 0).unwrap_or(0);
                    ops.push(ScriptOp::ClearFlag {
                        flag: format!("flags:0x{flag:04X}"),
                    });
                    cursor = next_cursor;
                }
                OP_CALL => {
                    let ptr = read_u32_le(&args, 0).unwrap_or(0);
                    let target = resolve_branch_target(
                        rom,
                        ptr,
                        cursor,
                        depth,
                        config.max_depth,
                        &mut labels,
                        &mut queue,
                    )?;
                    ops.push(ScriptOp::Call { target });
                    cursor = next_cursor;
                }
                OP_GOTO => {
                    let ptr = read_u32_le(&args, 0).unwrap_or(0);
                    let target = resolve_branch_target(
                        rom,
                        ptr,
                        cursor,
                        depth,
                        config.max_depth,
                        &mut labels,
                        &mut queue,
                    )?;
                    ops.push(ScriptOp::Jump { target });
                    break;
                }
                OP_CHECKFLAG => {
                    let flag = read_u16_le(&args, 0).unwrap_or(0);
                    if let Ok((OP_GOTO_IF, next_args, after_branch)) =
                        read_instruction(rom, next_cursor)
                    {
                        let cond_byte = read_u8(&next_args, 0).unwrap_or(0xFF);
                        let condition = match cond_byte {
                            COND_EQ => Some(BranchCondition::FlagSet {
                                flag: format!("flags:0x{flag:04X}"),
                            }),
                            COND_LT => Some(BranchCondition::FlagClear {
                                flag: format!("flags:0x{flag:04X}"),
                            }),
                            _ => None,
                        };
                        if let Some(condition) = condition {
                            let ptr = read_u32_le(&next_args, 1).unwrap_or(0);
                            let target = resolve_branch_target(
                                rom,
                                ptr,
                                next_cursor,
                                depth,
                                config.max_depth,
                                &mut labels,
                                &mut queue,
                            )?;
                            ops.push(ScriptOp::BranchIf { condition, target });
                            cursor = after_branch;
                            continue;
                        }
                    }
                    ops.push(ScriptOp::RawOp {
                        opcode: u32::from(opcode),
                        args,
                    });
                    cursor = next_cursor;
                }
                OP_COMPARE => {
                    let var = read_u16_le(&args, 0).unwrap_or(0);
                    let value = i64::from(read_u16_le(&args, 2).unwrap_or(0));
                    if let Ok((OP_GOTO_IF, next_args, after_branch)) =
                        read_instruction(rom, next_cursor)
                    {
                        let cond_byte = read_u8(&next_args, 0).unwrap_or(0xFF);
                        let var_ref = format!("vars:0x{var:04X}");
                        let condition = match cond_byte {
                            COND_EQ => Some(BranchCondition::VarEquals {
                                var: var_ref,
                                value,
                            }),
                            COND_NE => Some(BranchCondition::VarNotEquals {
                                var: var_ref,
                                value,
                            }),
                            COND_LT => Some(BranchCondition::VarLessThan {
                                var: var_ref,
                                value,
                            }),
                            COND_GE => Some(BranchCondition::VarGreaterOrEqual {
                                var: var_ref,
                                value,
                            }),
                            _ => None,
                        };
                        if let Some(condition) = condition {
                            let ptr = read_u32_le(&next_args, 1).unwrap_or(0);
                            let target = resolve_branch_target(
                                rom,
                                ptr,
                                next_cursor,
                                depth,
                                config.max_depth,
                                &mut labels,
                                &mut queue,
                            )?;
                            ops.push(ScriptOp::BranchIf { condition, target });
                            cursor = after_branch;
                            continue;
                        }
                    }
                    ops.push(ScriptOp::RawOp {
                        opcode: u32::from(opcode),
                        args,
                    });
                    cursor = next_cursor;
                }
                OP_LOADPOINTER => {
                    let bank = read_u8(&args, 0).unwrap_or(0xFF);
                    let ptr = read_u32_le(&args, 1).unwrap_or(0);
                    if bank == 0 {
                        if let Ok((OP_CALLSTD, next_args, after_std)) =
                            read_instruction(rom, next_cursor)
                        {
                            if read_u8(&next_args, 0) == Some(config.msgbox_callstd) {
                                let text_off =
                                    resolve_rom_ptr(rom, ptr, cursor).map_err(|d| vec![*d])?;
                                if let Ok(text) = decode_gen3_script_text(rom, text_off, config) {
                                    ops.push(ScriptOp::Message { text });
                                    cursor = after_std;
                                    continue;
                                }
                            }
                        }
                    }
                    ops.push(ScriptOp::RawOp {
                        opcode: u32::from(opcode),
                        args,
                    });
                    cursor = next_cursor;
                }
                OP_APPLYMOVEMENT => {
                    let actor_id = read_u16_le(&args, 0).unwrap_or(0);
                    let ptr = read_u32_le(&args, 2).unwrap_or(0);
                    let mov_off = resolve_rom_ptr(rom, ptr, cursor).map_err(|d| vec![*d])?;
                    if let Ok((OP_WAITMOVEMENT, next_args, after_wait)) =
                        read_instruction(rom, next_cursor)
                    {
                        if read_u16_le(&next_args, 0) == Some(actor_id) {
                            if let Some(steps) = decode_movement_steps(rom, mov_off) {
                                ops.push(ScriptOp::MoveActor {
                                    actor: format!("actors:{actor_id}"),
                                    steps,
                                });
                                cursor = after_wait;
                                continue;
                            }
                        }
                    }
                    ops.push(ScriptOp::RawOp {
                        opcode: u32::from(opcode),
                        args,
                    });
                    cursor = next_cursor;
                }
                OP_WARP => {
                    let bank = read_u8(&args, 0).unwrap_or(0);
                    let map = read_u8(&args, 1).unwrap_or(0);
                    let warp_id = read_u8(&args, 2).unwrap_or(WARP_ID_USE_COORDS);
                    let x = read_u16_le(&args, 3).unwrap_or(0);
                    let y = read_u16_le(&args, 5).unwrap_or(0);
                    let map_ref = if warp_id == WARP_ID_USE_COORDS {
                        format!("maps:{bank}:{map}")
                    } else {
                        format!("maps:{bank}:{map}:{warp_id}")
                    };
                    ops.push(ScriptOp::Warp {
                        map_ref,
                        x,
                        y,
                        direction: None,
                    });
                    cursor = next_cursor;
                }
                OP_TRAINERBATTLE => {
                    let kind = read_u8(&args, 0).unwrap_or(0xFF);
                    let trainer_id = read_u16_le(&args, 1).unwrap_or(0);
                    let reserved = read_u16_le(&args, 3).unwrap_or(1);
                    let defeat_ptr = read_u32_le(&args, 5).unwrap_or(0);
                    let is_empty_defeat = kind == TRAINER_BATTLE_NO_INTRO
                        && reserved == 0
                        && decode_gba_rom_ptr(defeat_ptr)
                            .and_then(|off| rom.get(off))
                            .copied()
                            == Some(GEN3_TEXT_TERMINATOR);
                    if is_empty_defeat {
                        ops.push(ScriptOp::StartTrainerBattle {
                            trainer_ref: format!("trainers:{trainer_id}"),
                        });
                    } else {
                        ops.push(ScriptOp::RawOp {
                            opcode: u32::from(opcode),
                            args,
                        });
                    }
                    cursor = next_cursor;
                }
                OP_SETWILDBATTLE => {
                    let species = read_u16_le(&args, 0).unwrap_or(0);
                    let level = read_u8(&args, 2).unwrap_or(0);
                    let item = read_u16_le(&args, 3).unwrap_or(0);
                    if item == 0 {
                        if let Ok((OP_DOWILDBATTLE, _, after_wild)) =
                            read_instruction(rom, next_cursor)
                        {
                            ops.push(ScriptOp::StartWildEncounter {
                                species_ref: format!("species:{species}"),
                                level: u16::from(level),
                            });
                            cursor = after_wild;
                            continue;
                        }
                    }
                    ops.push(ScriptOp::RawOp {
                        opcode: u32::from(opcode),
                        args,
                    });
                    cursor = next_cursor;
                }
                OP_GOTO_IF => {
                    return Err(vec![diag(
                        "UNRELOCATABLE_RAW_POINTER",
                        None,
                        format!(
                            "unmodeled or standalone goto_if (0x06) at 0x{cursor:X} cannot be preserved as RawOp without relocating its branch target"
                        ),
                        BTreeMap::from([
                            ("offset".to_string(), format!("0x{cursor:X}")),
                            ("opcode".to_string(), "0x06".to_string()),
                        ]),
                        "Pair goto_if with a supported checkflag/compare condition (EQ/NE/LT/GE) or add IR support for this conditional branch.",
                    )]);
                }
                _ => {
                    ops.push(ScriptOp::RawOp {
                        opcode: u32::from(opcode),
                        args,
                    });
                    cursor = next_cursor;
                }
            }
        }

        blocks.push(ScriptBlock {
            label: block_label,
            ops,
        });
    }

    Ok(ScriptProgram {
        entry: "main".to_string(),
        blocks,
        metadata: BTreeMap::new(),
    })
}

// --- Compiler operand parsing & lowering ---

pub(crate) const fn is_valid_gen3_var_id(id: u16) -> bool {
    matches!(id, 0x4000..=0x40FF | 0x8000..=0x8015)
}

pub(crate) const fn is_valid_gen3_flag_id(id: u16) -> bool {
    matches!(id, 0x0001..=0x095F | 0x4000..=0x407F)
}

fn parse_valid_gen3_flag(raw: &str, field_path: String) -> Result<u16, Box<AuthoringDiagnostic>> {
    let Some(id) = parse_u16_ref(raw) else {
        return Err(Box::new(invalid_operand_diag(
            field_path,
            "flag",
            raw,
            "Use a Gen 3 flag ID such as 'flags:0x0800' or 'flags:0x4000'.",
        )));
    };
    if !is_valid_gen3_flag_id(id) {
        return Err(Box::new(diag(
            "INVALID_SCRIPT_FLAG",
            Some(field_path),
            format!(
                "flag ID 0x{id:04X} is outside Gen 3 save (0x0001..=0x095F) and special (0x4000..=0x407F) ranges"
            ),
            BTreeMap::from([
                ("flag".to_string(), format!("0x{id:04X}")),
                (
                    "allowed_ranges".to_string(),
                    "0x0001..=0x095F, 0x4000..=0x407F".to_string(),
                ),
            ]),
            "Use a Gen 3 save flag (0x0001..=0x095F) or special flag (0x4000..=0x407F).",
        )));
    }
    Ok(id)
}

/// `7` or `kind:7`. A longer id means a record that its last number alone doesn't.
fn parse_u16_ref(raw: &str) -> Option<u16> {
    let after_colon = match raw.split_once(':') {
        Some((kind, tail)) if kind.parse::<u16>().is_err() && !tail.contains(':') => tail,
        Some(_) => return None,
        None => raw,
    };
    let token = after_colon
        .rsplit_once('.')
        .map_or(after_colon, |(_, tail)| tail);
    if let Some(hex) = token
        .strip_prefix("0x")
        .or_else(|| token.strip_prefix("0X"))
    {
        u16::from_str_radix(hex, 16).ok()
    } else {
        token.parse::<u16>().ok()
    }
}

fn parse_map_ref(raw: &str) -> Option<(u8, u8, u8)> {
    let named = raw.strip_prefix("maps:");
    let body = named.unwrap_or(raw);
    let mut parts = body.split(':');
    let bank = parts.next()?.parse::<u8>().ok()?;
    let map = parts.next()?.parse::<u8>().ok()?;
    let warp_id = match parts.next() {
        // Without `maps:` this is the id of something on the map.
        Some(w) if named.is_some() => w.parse::<u8>().ok()?,
        Some(_) => return None,
        None => WARP_ID_USE_COORDS,
    };
    if parts.next().is_some() {
        return None;
    }
    Some((bank, map, warp_id))
}

fn invalid_operand_diag(
    field_path: String,
    kind: &str,
    value: &str,
    hint: &str,
) -> AuthoringDiagnostic {
    diag(
        "INVALID_SCRIPT_OPERAND",
        Some(field_path),
        format!("invalid {kind} operand '{value}'"),
        BTreeMap::from([
            ("kind".to_string(), kind.to_string()),
            ("value".to_string(), value.to_string()),
        ]),
        hint,
    )
}

enum LoweredOp {
    Bytes(Vec<u8>),
    JumpLabel {
        opcode: u8,
        target: String,
    },
    BranchFlag {
        flag: u16,
        cond: u8,
        target: String,
    },
    BranchVar {
        var: u16,
        value: u16,
        cond: u8,
        target: String,
    },
    Message {
        string_idx: usize,
        callstd: u8,
    },
    MoveActor {
        actor_id: u16,
        movement_idx: usize,
    },
    TrainerBattle {
        trainer_id: u16,
        empty_string_idx: usize,
    },
}

impl LoweredOp {
    fn byte_len(&self) -> usize {
        match self {
            Self::Bytes(b) => b.len(),
            Self::JumpLabel { .. } => 5,
            Self::BranchFlag { .. } => 9, // checkflag(3) + goto_if(6)
            Self::BranchVar { .. } => 11, // compare(5) + goto_if(6)
            Self::Message { .. } => 8,    // loadpointer(6) + callstd(2)
            Self::MoveActor { .. } => 10, // applymovement(7) + waitmovement(3)
            Self::TrainerBattle { .. } => 10, // trainerbattle kind 3 (1 + 9)
        }
    }
}

fn intern_pool(pool: &mut Vec<Vec<u8>>, payload: Vec<u8>) -> usize {
    if let Some(pos) = pool.iter().position(|existing| *existing == payload) {
        return pos;
    }
    let idx = pool.len();
    pool.push(payload);
    idx
}

fn free_space_diag(err: &FreeSpaceError) -> AuthoringDiagnostic {
    let fix = match err {
        FreeSpaceError::Unconfigured => {
            "Declare at least one [[free_space]] range in the active Gen 3 profile."
        }
        FreeSpaceError::Exhausted { .. } => {
            "Shorten script/dialogue payloads or add a larger [[free_space]] range in the profile."
        }
        _ => "Verify the profile's [[free_space]] ranges and ROM bounds.",
    };
    diag(err.code(), None, err.to_string(), BTreeMap::new(), fix)
}

fn validate_raw_op_args(
    op_byte: u8,
    args: &[u8],
    op_path: &str,
    config: &Gen3ScriptConfig,
) -> Result<(), Box<AuthoringDiagnostic>> {
    let pointer_bearing = op_byte == OP_TRAINERBATTLE
        || lookup_opcode_spec(op_byte)
            .is_some_and(|spec| spec.args.contains(&OpcodeArgKind::U32Ptr));
    if pointer_bearing {
        return Err(Box::new(diag(
            "UNRELOCATABLE_RAW_POINTER",
            Some(format!("{op_path}/opcode")),
            format!(
                "RawOp 0x{op_byte:02X} carries an absolute ROM pointer that cannot be safely relocated"
            ),
            BTreeMap::from([("opcode".to_string(), format!("0x{op_byte:02X}"))]),
            "Use the structured ScriptOp variant (Jump, Call, BranchIf, Message, MoveActor, or StartTrainerBattle) instead of a pointer-bearing RawOp.",
        )));
    }
    let Some(spec) = lookup_opcode_spec(op_byte) else {
        return Err(Box::new(diag(
            "UNKNOWN_SCRIPT_OPCODE",
            Some(format!("{op_path}/opcode")),
            format!("unknown Gen 3 script opcode 0x{op_byte:02X}"),
            BTreeMap::from([("opcode".to_string(), format!("0x{op_byte:02X}"))]),
            "Use a verified opcode from GEN3_OPCODE_SPECS or add its operand-width spec.",
        )));
    };
    let expected = spec.fixed_arg_len();
    if args.len() != expected {
        return Err(Box::new(diag(
            "INVALID_RAW_OP_ARGS",
            Some(format!("{op_path}/args")),
            format!(
                "RawOp 0x{op_byte:02X} expects {expected} operand byte(s), got {}",
                args.len()
            ),
            BTreeMap::from([
                ("opcode".to_string(), format!("0x{op_byte:02X}")),
                ("expected_len".to_string(), expected.to_string()),
                ("actual_len".to_string(), args.len().to_string()),
            ]),
            format!("Provide exactly {expected} operand byte(s) for opcode 0x{op_byte:02X}."),
        )));
    }
    let var_offsets: &[usize] = match op_byte {
        0x16..=0x18 | 0x1A | OP_COMPARE => &[0],
        0x19 => &[0, 2],
        _ => &[],
    };
    for &off in var_offsets {
        if let Some(var_id) = read_u16_le(args, off) {
            if !is_valid_gen3_var_id(var_id) {
                return Err(Box::new(diag(
                    "INVALID_SCRIPT_VAR",
                    Some(format!("{op_path}/args")),
                    format!(
                        "RawOp 0x{op_byte:02X} variable ID 0x{var_id:04X} is outside Gen 3 save (0x4000..=0x40FF) and special (0x8000..=0x8015) ranges"
                    ),
                    BTreeMap::from([
                        ("opcode".to_string(), format!("0x{op_byte:02X}")),
                        ("var".to_string(), format!("0x{var_id:04X}")),
                        (
                            "allowed_ranges".to_string(),
                            "0x4000..=0x40FF, 0x8000..=0x8015".to_string(),
                        ),
                    ]),
                    "Use a Gen 3 save variable (0x4000..=0x40FF) or special variable (0x8000..=0x8015, e.g. 0x800D).",
                )));
            }
        }
    }
    if matches!(op_byte, OP_SETFLAG | OP_CLEARFLAG | OP_CHECKFLAG) {
        if let Some(flag_id) = read_u16_le(args, 0) {
            if !is_valid_gen3_flag_id(flag_id) {
                return Err(Box::new(diag(
                    "INVALID_SCRIPT_FLAG",
                    Some(format!("{op_path}/args")),
                    format!(
                        "RawOp 0x{op_byte:02X} flag ID 0x{flag_id:04X} is outside Gen 3 save (0x0001..=0x095F) and special (0x4000..=0x407F) ranges"
                    ),
                    BTreeMap::from([
                        ("opcode".to_string(), format!("0x{op_byte:02X}")),
                        ("flag".to_string(), format!("0x{flag_id:04X}")),
                        (
                            "allowed_ranges".to_string(),
                            "0x0001..=0x095F, 0x4000..=0x407F".to_string(),
                        ),
                    ]),
                    "Use a Gen 3 save flag (0x0001..=0x095F) or special flag (0x4000..=0x407F).",
                )));
            }
        }
    }
    if op_byte == OP_WARP {
        if let (Some(bank), Some(map)) = (read_u8(args, 0), read_u8(args, 1)) {
            config.check_map(bank, map, format!("{op_path}/args"))?;
        }
    }
    if op_byte == OP_SETWILDBATTLE {
        if let Some(sp) = read_u16_le(args, 0) {
            if sp == 0 || sp > config.max_species_id {
                return Err(Box::new(diag(
                    "INVALID_ENTITY_REF",
                    Some(format!("{op_path}/args")),
                    format!(
                        "RawOp setwildbattle species ID {sp} is outside the active profile's species table bounds (1..={})",
                        config.max_species_id
                    ),
                    BTreeMap::from([
                        ("species_id".to_string(), sp.to_string()),
                        ("max_species_id".to_string(), config.max_species_id.to_string()),
                    ]),
                    format!(
                        "Use a valid species ID between 1 and {}.",
                        config.max_species_id
                    ),
                )));
            }
        }
        if let Some(lvl) = read_u8(args, 2) {
            if !(1..=100).contains(&lvl) {
                return Err(Box::new(invalid_operand_diag(
                    format!("{op_path}/args"),
                    "level",
                    &lvl.to_string(),
                    "Provide a wild encounter level between 1 and 100.",
                )));
            }
        }
    }
    Ok(())
}

fn block_terminates(ops: &[ScriptOp]) -> bool {
    match ops.last() {
        Some(ScriptOp::End | ScriptOp::Return | ScriptOp::Jump { .. }) => true,
        Some(ScriptOp::RawOp { opcode, .. }) => u8::try_from(*opcode)
            .ok()
            .and_then(lookup_opcode_spec)
            .is_some_and(|spec| spec.terminates_block),
        _ => false,
    }
}

/// Compiles a [`ScriptProgram`] into aligned Gen 3 bytecode + string/movement pools in free space.
pub fn compile_script(
    program: &ScriptProgram,
    session: &mut AllocationSession<'_>,
    config: &Gen3ScriptConfig,
) -> Result<CompiledScript, Vec<AuthoringDiagnostic>> {
    let mut diagnostics = validate_script_program(program, &gen3_script_verbs());
    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }

    // Place the entry block first so entry_offset == allocated base offset.
    let mut ordered_blocks: Vec<(usize, &ScriptBlock)> = Vec::with_capacity(program.blocks.len());
    if let Some((idx, entry_block)) = program
        .blocks
        .iter()
        .enumerate()
        .find(|(_, b)| b.label == program.entry)
    {
        ordered_blocks.push((idx, entry_block));
    }
    for (idx, block) in program.blocks.iter().enumerate() {
        if block.label != program.entry {
            ordered_blocks.push((idx, block));
        }
    }

    // Pass 1: lower ops, validate operands, encode pools, and compute exact relative offsets.
    let mut string_pool: Vec<Vec<u8>> = Vec::new();
    let mut movement_pool: Vec<Vec<u8>> = Vec::new();
    let mut lowered_blocks: Vec<(String, Vec<LoweredOp>)> =
        Vec::with_capacity(ordered_blocks.len());

    for (block_idx, block) in &ordered_blocks {
        if !block_terminates(&block.ops) {
            diagnostics.push(diag(
                "UNTERMINATED_SCRIPT_BLOCK",
                Some(format!("/blocks/{block_idx}/ops")),
                format!(
                    "block '{}' must terminate with end, return, or jump so execution cannot fall through into pooled data",
                    block.label
                ),
                BTreeMap::from([("block".to_string(), block.label.clone())]),
                "Append End, Return, or Jump as the final operation of this block.",
            ));
        }
        let mut lowered = Vec::with_capacity(block.ops.len());
        for (op_idx, op) in block.ops.iter().enumerate() {
            let op_path = format!("/blocks/{block_idx}/ops/{op_idx}");
            match op {
                ScriptOp::LockPlayer => lowered.push(LoweredOp::Bytes(vec![OP_LOCK])),
                ScriptOp::ReleasePlayer => lowered.push(LoweredOp::Bytes(vec![OP_RELEASE])),
                ScriptOp::FacePlayer => lowered.push(LoweredOp::Bytes(vec![OP_FACEPLAYER])),
                ScriptOp::Return => lowered.push(LoweredOp::Bytes(vec![OP_RETURN])),
                ScriptOp::End => lowered.push(LoweredOp::Bytes(vec![OP_END])),
                ScriptOp::SetFlag { flag } => {
                    match parse_valid_gen3_flag(flag, format!("{op_path}/flag")) {
                        Ok(id) => {
                            let [lo, hi] = id.to_le_bytes();
                            lowered.push(LoweredOp::Bytes(vec![OP_SETFLAG, lo, hi]));
                        }
                        Err(err) => diagnostics.push(*err),
                    }
                }
                ScriptOp::ClearFlag { flag } => {
                    match parse_valid_gen3_flag(flag, format!("{op_path}/flag")) {
                        Ok(id) => {
                            let [lo, hi] = id.to_le_bytes();
                            lowered.push(LoweredOp::Bytes(vec![OP_CLEARFLAG, lo, hi]));
                        }
                        Err(err) => diagnostics.push(*err),
                    }
                }
                ScriptOp::Jump { target } => lowered.push(LoweredOp::JumpLabel {
                    opcode: OP_GOTO,
                    target: target.clone(),
                }),
                ScriptOp::Call { target } => lowered.push(LoweredOp::JumpLabel {
                    opcode: OP_CALL,
                    target: target.clone(),
                }),
                ScriptOp::BranchIf { condition, target } => match condition {
                    BranchCondition::FlagSet { flag } => {
                        match parse_valid_gen3_flag(flag, format!("{op_path}/condition/flag")) {
                            Ok(id) => lowered.push(LoweredOp::BranchFlag {
                                flag: id,
                                cond: COND_EQ,
                                target: target.clone(),
                            }),
                            Err(err) => diagnostics.push(*err),
                        }
                    }
                    BranchCondition::FlagClear { flag } => {
                        match parse_valid_gen3_flag(flag, format!("{op_path}/condition/flag")) {
                            Ok(id) => lowered.push(LoweredOp::BranchFlag {
                                flag: id,
                                cond: COND_LT,
                                target: target.clone(),
                            }),
                            Err(err) => diagnostics.push(*err),
                        }
                    }
                    BranchCondition::VarEquals { var, value }
                    | BranchCondition::VarNotEquals { var, value }
                    | BranchCondition::VarLessThan { var, value }
                    | BranchCondition::VarGreaterOrEqual { var, value } => {
                        let cond = match condition {
                            BranchCondition::VarEquals { .. } => COND_EQ,
                            BranchCondition::VarNotEquals { .. } => COND_NE,
                            BranchCondition::VarLessThan { .. } => COND_LT,
                            BranchCondition::VarGreaterOrEqual { .. } => COND_GE,
                            _ => COND_EQ,
                        };
                        let var_id = parse_u16_ref(var);
                        let val_u16 = u16::try_from(*value).ok();
                        match (var_id, val_u16) {
                            (Some(v), _) if !is_valid_gen3_var_id(v) => {
                                diagnostics.push(diag(
                                    "INVALID_SCRIPT_VAR",
                                    Some(format!("{op_path}/condition/var")),
                                    format!(
                                        "variable ID 0x{v:04X} is outside Gen 3 save (0x4000..=0x40FF) and special (0x8000..=0x8015) ranges"
                                    ),
                                    BTreeMap::from([
                                        ("var".to_string(), format!("0x{v:04X}")),
                                        ("allowed_ranges".to_string(), "0x4000..=0x40FF, 0x8000..=0x8015".to_string()),
                                    ]),
                                    "Use a Gen 3 save variable (0x4000..=0x40FF) or special variable (0x8000..=0x8015, e.g. vars:0x800D).",
                                ));
                            }
                            (Some(v), Some(val)) => {
                                lowered.push(LoweredOp::BranchVar {
                                    var: v,
                                    value: val,
                                    cond,
                                    target: target.clone(),
                                });
                            }
                            (None, _) => diagnostics.push(invalid_operand_diag(
                                format!("{op_path}/condition/var"),
                                "var",
                                var,
                                "Use a Gen 3 variable ID such as 'vars:0x4001' or 'vars:0x800D'.",
                            )),
                            (_, None) => diagnostics.push(invalid_operand_diag(
                                format!("{op_path}/condition/value"),
                                "u16",
                                &value.to_string(),
                                "Provide a comparison value between 0 and 65535.",
                            )),
                        }
                    }
                },
                ScriptOp::Message { text } => {
                    let field_path = format!("{op_path}/text");
                    match encode_gen3_script_text(text, config, Some(&field_path)) {
                        Ok(bytes) => {
                            let string_idx = intern_pool(&mut string_pool, bytes);
                            lowered.push(LoweredOp::Message {
                                string_idx,
                                callstd: config.msgbox_callstd,
                            });
                        }
                        Err(err) => diagnostics.push(*err),
                    }
                }
                ScriptOp::MoveActor { actor, steps } => match parse_u16_ref(actor) {
                    Some(actor_id) => {
                        let total_steps = steps.iter().fold(0usize, |acc, step| {
                            acc.saturating_add(usize::from(step.count))
                        });
                        if total_steps >= MAX_MOVEMENT_BYTES {
                            diagnostics.push(diag(
                                "INVALID_MOVEMENT_STEPS",
                                Some(format!("{op_path}/steps")),
                                format!(
                                    "total movement steps ({total_steps}) exceed the {}-tile limit",
                                    MAX_MOVEMENT_BYTES - 1
                                ),
                                BTreeMap::from([
                                    (
                                        "max_steps".to_string(),
                                        (MAX_MOVEMENT_BYTES - 1).to_string(),
                                    ),
                                    ("actual_steps".to_string(), total_steps.to_string()),
                                ]),
                                "Keep total movement steps under 256 tiles.",
                            ));
                        } else {
                            let mut mov = Vec::with_capacity(total_steps.saturating_add(1));
                            for step in steps {
                                let byte = encode_direction_byte(step.direction);
                                for _ in 0..step.count {
                                    mov.push(byte);
                                }
                            }
                            mov.push(GEN3_MOVEMENT_TERMINATOR);
                            let movement_idx = intern_pool(&mut movement_pool, mov);
                            lowered.push(LoweredOp::MoveActor {
                                actor_id,
                                movement_idx,
                            });
                        }
                    }
                    None => diagnostics.push(invalid_operand_diag(
                        format!("{op_path}/actor"),
                        "actor",
                        actor,
                        "Use a person's record id or $ref, or a local_id such as 'actors:1' or '1'.",
                    )),
                },
                ScriptOp::Warp {
                    map_ref,
                    x,
                    y,
                    direction,
                } => {
                    if direction.is_some() {
                        diagnostics.push(diag(
                            "UNSUPPORTED_WARP_DIRECTION",
                            Some(format!("{op_path}/direction")),
                            "Gen 3 warp (0x39) does not encode a destination facing direction"
                                .to_string(),
                            BTreeMap::new(),
                            "Omit warp direction or set it to null for Gen 3 warp opcodes.",
                        ));
                        continue;
                    }
                    match parse_map_ref(map_ref) {
                        Some((bank, map, warp_id)) => {
                            if let Err(err) =
                                config.check_map(bank, map, format!("{op_path}/map_ref"))
                            {
                                diagnostics.push(*err);
                            }
                            let [x_lo, x_hi] = x.to_le_bytes();
                            let [y_lo, y_hi] = y.to_le_bytes();
                            lowered.push(LoweredOp::Bytes(vec![
                                OP_WARP, bank, map, warp_id, x_lo, x_hi, y_lo, y_hi,
                            ]));
                        }
                        None => diagnostics.push(invalid_operand_diag(
                            format!("{op_path}/map_ref"),
                            "map_ref",
                            map_ref,
                            "Use 'maps:<bank>:<map>' (e.g. 'maps:0:2').",
                        )),
                    }
                }
                ScriptOp::StartTrainerBattle { trainer_ref } => match parse_u16_ref(trainer_ref) {
                    Some(trainer_id)
                        if trainer_id >= 1 && trainer_id <= config.max_trainer_id =>
                    {
                        let empty_string_idx =
                            intern_pool(&mut string_pool, vec![GEN3_TEXT_TERMINATOR]);
                        lowered.push(LoweredOp::TrainerBattle {
                            trainer_id,
                            empty_string_idx,
                        });
                    }
                    Some(trainer_id) => diagnostics.push(diag(
                        "INVALID_ENTITY_REF",
                        Some(format!("{op_path}/trainer_ref")),
                        format!(
                            "trainer ID {trainer_id} is outside the active profile's trainer table bounds (1..={})",
                            config.max_trainer_id
                        ),
                        BTreeMap::from([
                            ("trainer_id".to_string(), trainer_id.to_string()),
                            ("max_trainer_id".to_string(), config.max_trainer_id.to_string()),
                        ]),
                        format!(
                            "Use a valid trainer reference between 'trainers:1' and 'trainers:{}'.",
                            config.max_trainer_id
                        ),
                    )),
                    None => diagnostics.push(invalid_operand_diag(
                        format!("{op_path}/trainer_ref"),
                        "trainer_ref",
                        trainer_ref,
                        "Use a u16 trainer reference such as 'trainers:42'.",
                    )),
                },
                ScriptOp::StartWildEncounter { species_ref, level } => {
                    let species = parse_u16_ref(species_ref);
                    let lvl = u8::try_from(*level)
                        .ok()
                        .filter(|&l| (1..=100).contains(&l));
                    let valid_species = match species {
                        Some(sp) if sp >= 1 && sp <= config.max_species_id => Some(sp),
                        Some(sp) => {
                            diagnostics.push(diag(
                                "INVALID_ENTITY_REF",
                                Some(format!("{op_path}/species_ref")),
                                format!(
                                    "species ID {sp} is outside the active profile's species table bounds (1..={})",
                                    config.max_species_id
                                ),
                                BTreeMap::from([
                                    ("species_id".to_string(), sp.to_string()),
                                    ("max_species_id".to_string(), config.max_species_id.to_string()),
                                ]),
                                format!(
                                    "Use a valid species reference between 'species:1' and 'species:{}'.",
                                    config.max_species_id
                                ),
                            ));
                            None
                        }
                        None => {
                            diagnostics.push(invalid_operand_diag(
                                format!("{op_path}/species_ref"),
                                "species_ref",
                                species_ref,
                                "Use a u16 species reference such as 'species:1'.",
                            ));
                            None
                        }
                    };
                    if lvl.is_none() {
                        diagnostics.push(invalid_operand_diag(
                            format!("{op_path}/level"),
                            "level",
                            &level.to_string(),
                            "Provide a wild encounter level between 1 and 100.",
                        ));
                    }
                    if let (Some(sp), Some(l)) = (valid_species, lvl) {
                        let [sp_lo, sp_hi] = sp.to_le_bytes();
                        lowered.push(LoweredOp::Bytes(vec![
                            OP_SETWILDBATTLE,
                            sp_lo,
                            sp_hi,
                            l,
                            0x00,
                            0x00,
                            OP_DOWILDBATTLE,
                        ]));
                    }
                }
                ScriptOp::RawOp { opcode, args } => match u8::try_from(*opcode) {
                    Ok(op_byte) => match validate_raw_op_args(op_byte, args, &op_path, config) {
                        Ok(()) => {
                            let mut bytes = Vec::with_capacity(args.len().saturating_add(1));
                            bytes.push(op_byte);
                            bytes.extend_from_slice(args);
                            lowered.push(LoweredOp::Bytes(bytes));
                        }
                        Err(err) => diagnostics.push(*err),
                    },
                    Err(_) => diagnostics.push(invalid_operand_diag(
                        format!("{op_path}/opcode"),
                        "raw_opcode",
                        &opcode.to_string(),
                        "Gen 3 XSE opcodes must be single-byte values (0..=255).",
                    )),
                },
                ScriptOp::Verb { name, .. } => {
                    // Validated above; any remaining verb is unsupported by this compiler.
                    diagnostics.push(diag(
                        "UNKNOWN_SCRIPT_VERB",
                        Some(op_path),
                        format!("script verb '{name}' has no Gen 3 bytecode lowering"),
                        BTreeMap::from([("verb".to_string(), name.clone())]),
                        "Use a core ScriptOp or emit a RawOp.",
                    ));
                }
            }
        }
        lowered_blocks.push((block.label.clone(), lowered));
    }

    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }

    // Compute exact relative offsets for blocks, strings, and movements.
    let mut cursor = 0usize;
    let mut block_rel_offsets: BTreeMap<String, usize> = BTreeMap::new();
    for (label, ops) in &lowered_blocks {
        block_rel_offsets.insert(label.clone(), cursor);
        for op in ops {
            cursor = cursor.checked_add(op.byte_len()).ok_or_else(|| {
                vec![diag(
                    "SCRIPT_SIZE_OVERFLOW",
                    None,
                    "compiled script size overflowed address space".to_string(),
                    BTreeMap::new(),
                    "Reduce script size.",
                )]
            })?;
        }
    }

    let mut string_rel_offsets = Vec::with_capacity(string_pool.len());
    for payload in &string_pool {
        string_rel_offsets.push(cursor);
        cursor = cursor.checked_add(payload.len()).ok_or_else(|| {
            vec![diag(
                "SCRIPT_SIZE_OVERFLOW",
                None,
                "compiled script string pool overflowed address space".to_string(),
                BTreeMap::new(),
                "Shorten dialogue strings.",
            )]
        })?;
    }

    let mut movement_rel_offsets = Vec::with_capacity(movement_pool.len());
    for payload in &movement_pool {
        movement_rel_offsets.push(cursor);
        cursor = cursor.checked_add(payload.len()).ok_or_else(|| {
            vec![diag(
                "SCRIPT_SIZE_OVERFLOW",
                None,
                "compiled script movement pool overflowed address space".to_string(),
                BTreeMap::new(),
                "Shorten movement sequences.",
            )]
        })?;
    }

    let total_bytes = cursor;
    let alloc_base = session
        .allocate(total_bytes, DEFAULT_FREE_SPACE_ALIGN)
        .map_err(|err| vec![free_space_diag(&err)])?;
    let entry_ptr = encode_gba_rom_ptr(alloc_base).ok_or_else(|| {
        vec![diag(
            "INVALID_SCRIPT_POINTER",
            None,
            format!("allocated offset 0x{alloc_base:X} exceeds 32 MiB GBA address space"),
            BTreeMap::new(),
            "Keep [[free_space]] ranges below 0x02000000.",
        )]
    })?;

    let ptr_at = |rel: usize| -> Result<u32, Vec<AuthoringDiagnostic>> {
        let abs = alloc_base.checked_add(rel).ok_or_else(|| {
            vec![diag(
                "SCRIPT_SIZE_OVERFLOW",
                None,
                "script pointer offset overflow".to_string(),
                BTreeMap::new(),
                "Reduce script size.",
            )]
        })?;
        encode_gba_rom_ptr(abs).ok_or_else(|| {
            vec![diag(
                "INVALID_SCRIPT_POINTER",
                None,
                format!("relocated pointer 0x{abs:X} exceeds 32 MiB GBA address space"),
                BTreeMap::new(),
                "Keep [[free_space]] ranges below 0x02000000.",
            )]
        })
    };

    let label_ptr = |target: &str| -> Result<u32, Vec<AuthoringDiagnostic>> {
        let rel = *block_rel_offsets.get(target).ok_or_else(|| {
            vec![diag(
                "UNDEFINED_LABEL",
                None,
                format!("missing block label '{target}' during emission"),
                BTreeMap::new(),
                "Define the target block label in ScriptProgram::blocks.",
            )]
        })?;
        ptr_at(rel)
    };

    // Pass 2: emit bytecode with resolved GBA pointers, followed by string & movement pools.
    let mut bytes = Vec::with_capacity(total_bytes);
    for (_, ops) in &lowered_blocks {
        for op in ops {
            match op {
                LoweredOp::Bytes(raw) => bytes.extend_from_slice(raw),
                LoweredOp::JumpLabel { opcode, target } => {
                    let ptr = label_ptr(target)?;
                    bytes.push(*opcode);
                    bytes.extend_from_slice(&ptr.to_le_bytes());
                }
                LoweredOp::BranchFlag { flag, cond, target } => {
                    let ptr = label_ptr(target)?;
                    bytes.push(OP_CHECKFLAG);
                    bytes.extend_from_slice(&flag.to_le_bytes());
                    bytes.push(OP_GOTO_IF);
                    bytes.push(*cond);
                    bytes.extend_from_slice(&ptr.to_le_bytes());
                }
                LoweredOp::BranchVar {
                    var,
                    value,
                    cond,
                    target,
                } => {
                    let ptr = label_ptr(target)?;
                    bytes.push(OP_COMPARE);
                    bytes.extend_from_slice(&var.to_le_bytes());
                    bytes.extend_from_slice(&value.to_le_bytes());
                    bytes.push(OP_GOTO_IF);
                    bytes.push(*cond);
                    bytes.extend_from_slice(&ptr.to_le_bytes());
                }
                LoweredOp::Message {
                    string_idx,
                    callstd,
                } => {
                    let rel = *string_rel_offsets.get(*string_idx).ok_or_else(|| {
                        vec![diag(
                            "INTERNAL_COMPILER_ERROR",
                            None,
                            "missing string pool entry".to_string(),
                            BTreeMap::new(),
                            "Report this internal compiler error.",
                        )]
                    })?;
                    let ptr = ptr_at(rel)?;
                    bytes.push(OP_LOADPOINTER);
                    bytes.push(0x00);
                    bytes.extend_from_slice(&ptr.to_le_bytes());
                    bytes.push(OP_CALLSTD);
                    bytes.push(*callstd);
                }
                LoweredOp::MoveActor {
                    actor_id,
                    movement_idx,
                } => {
                    let rel = *movement_rel_offsets.get(*movement_idx).ok_or_else(|| {
                        vec![diag(
                            "INTERNAL_COMPILER_ERROR",
                            None,
                            "missing movement pool entry".to_string(),
                            BTreeMap::new(),
                            "Report this internal compiler error.",
                        )]
                    })?;
                    let ptr = ptr_at(rel)?;
                    bytes.push(OP_APPLYMOVEMENT);
                    bytes.extend_from_slice(&actor_id.to_le_bytes());
                    bytes.extend_from_slice(&ptr.to_le_bytes());
                    bytes.push(OP_WAITMOVEMENT);
                    bytes.extend_from_slice(&actor_id.to_le_bytes());
                }
                LoweredOp::TrainerBattle {
                    trainer_id,
                    empty_string_idx,
                } => {
                    let rel = *string_rel_offsets.get(*empty_string_idx).ok_or_else(|| {
                        vec![diag(
                            "INTERNAL_COMPILER_ERROR",
                            None,
                            "missing defeat text pool entry".to_string(),
                            BTreeMap::new(),
                            "Report this internal compiler error.",
                        )]
                    })?;
                    let ptr = ptr_at(rel)?;
                    bytes.push(OP_TRAINERBATTLE);
                    bytes.push(TRAINER_BATTLE_NO_INTRO);
                    bytes.extend_from_slice(&trainer_id.to_le_bytes());
                    bytes.extend_from_slice(&0u16.to_le_bytes());
                    bytes.extend_from_slice(&ptr.to_le_bytes());
                }
            }
        }
    }

    for payload in &string_pool {
        bytes.extend_from_slice(payload);
    }
    for payload in &movement_pool {
        bytes.extend_from_slice(payload);
    }

    Ok(CompiledScript {
        entry_offset: alloc_base,
        entry_ptr,
        total_bytes,
        patches: vec![BytePatch {
            offset: alloc_base,
            bytes,
        }],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::gba_platform::FreeSpaceRange;
    use crate::adapters::gen3_engine::Gen3Adapter;
    use crate::sdk::{GameAdapter, ScriptArgValue};

    fn apply_patches(rom: &mut [u8], patches: &[BytePatch]) {
        for patch in patches {
            let end = patch.offset + patch.bytes.len();
            rom[patch.offset..end].copy_from_slice(&patch.bytes);
        }
    }

    #[test]
    fn gen3_charset_round_trips_dialogue_and_reports_unencodable_char() {
        let cfg = Gen3ScriptConfig::default();
        let encoded = encode_gen3_script_text("Hi, 12!\nGo?", &cfg, Some("/blocks/0/ops/0/text"))
            .expect("encode valid Gen 3 text");
        assert_eq!(
            encoded,
            vec![0xC2, 0xDD, 0xB8, 0x00, 0xA2, 0xA3, 0xAB, 0xFE, 0xC1, 0xE3, 0xAC, 0xFF]
        );
        let decoded = decode_gen3_script_text(&encoded, 0, &cfg).expect("decode Gen 3 text");
        assert_eq!(decoded, "Hi, 12!\nGo?");

        let mut custom = cfg.clone();
        custom.charset_overrides.push(('~', 0xF1));
        let custom_bytes =
            encode_gen3_script_text("A~B", &custom, None).expect("encode custom char");
        assert_eq!(custom_bytes, vec![0xBB, 0xF1, 0xBC, 0xFF]);
        assert_eq!(
            decode_gen3_script_text(&custom_bytes, 0, &custom).expect("decode custom"),
            "A~B"
        );

        let err = encode_gen3_script_text("Bad@Text", &cfg, Some("/blocks/0/ops/1/text"))
            .expect_err("reject unencodable char");
        assert_eq!(err.code, "UNENCODABLE_TEXT_CHAR");
        assert_eq!(err.severity, DiagnosticSeverity::Error);
        assert_eq!(err.field_path.as_deref(), Some("/blocks/0/ops/1/text"));
        assert!(err.suggested_fix.is_some());

        let unterminated = vec![0xBB, 0xBC, 0xBD];
        let term_err =
            decode_gen3_script_text(&unterminated, 0, &cfg).expect_err("reject unterminated text");
        assert_eq!(term_err.code, "UNTERMINATED_GEN3_TEXT");

        // 1,023 chars + 0xFF terminator (1,024 bytes) fits; 1,024 chars (1,025 bytes) fails closed
        let max_text = "A".repeat(MAX_GEN3_TEXT_BYTES - 1);
        let max_encoded =
            encode_gen3_script_text(&max_text, &cfg, None).expect("encode max-length Gen 3 text");
        assert_eq!(max_encoded.len(), MAX_GEN3_TEXT_BYTES);
        assert_eq!(
            decode_gen3_script_text(&max_encoded, 0, &cfg).expect("decode max-length Gen 3 text"),
            max_text
        );

        let too_long = "A".repeat(MAX_GEN3_TEXT_BYTES);
        let len_err = encode_gen3_script_text(&too_long, &cfg, Some("/blocks/0/ops/0/text"))
            .expect_err("reject 1,024-char text exceeding 1,024-byte limit");
        assert_eq!(len_err.code, "SCRIPT_TEXT_TOO_LONG");
        assert_eq!(len_err.field_path.as_deref(), Some("/blocks/0/ops/0/text"));
        assert!(len_err.suggested_fix.is_some());
    }

    #[test]
    fn disassemble_and_compile_round_trip_core_ops_and_raw_op_with_free_space_relocation() {
        let cfg = Gen3ScriptConfig::default();
        let mut base_rom = vec![0xFFu8; 0x2000];
        let text_offset = 0x0300usize;
        let text_bytes =
            encode_gen3_script_text("Hello world!", &cfg, None).expect("encode fixture text");
        base_rom[text_offset..text_offset + text_bytes.len()].copy_from_slice(&text_bytes);

        let empty_text_offset = 0x0340usize;
        base_rom[empty_text_offset] = GEN3_TEXT_TERMINATOR;

        let move_offset = 0x0380usize;
        // 2x Left (0x0A), 1x Up (0x09), 1x Down (0x08), 1x Right (0x0B), end (0xFE)
        base_rom[move_offset..move_offset + 6]
            .copy_from_slice(&[0x0A, 0x0A, 0x09, 0x08, 0x0B, 0xFE]);

        let sub_offset = 0x0280usize;
        // sub: clearflag 0x0800; return
        let sub_bytes: Vec<u8> = vec![0x2A, 0x00, 0x08, 0x03];
        base_rom[sub_offset..sub_offset + sub_bytes.len()].copy_from_slice(&sub_bytes);

        let main_offset = 0x0200usize;
        let text_ptr = encode_gba_rom_ptr(text_offset).expect("text ptr");
        let empty_ptr = encode_gba_rom_ptr(empty_text_offset).expect("empty ptr");
        let move_ptr = encode_gba_rom_ptr(move_offset).expect("move ptr");
        let sub_ptr = encode_gba_rom_ptr(sub_offset).expect("sub ptr");

        let mut main_bytes = Vec::new();
        main_bytes.push(0x6A); // lock
        main_bytes.push(0x5A); // faceplayer
                               // checkflag 0x0800; goto_if 1 (EQ), sub
        main_bytes.extend_from_slice(&[0x2B, 0x00, 0x08, 0x06, 0x01]);
        main_bytes.extend_from_slice(&sub_ptr.to_le_bytes());
        // compare 0x4001, 3; goto_if 4 (GE), sub
        main_bytes.extend_from_slice(&[0x21, 0x01, 0x40, 0x03, 0x00, 0x06, 0x04]);
        main_bytes.extend_from_slice(&sub_ptr.to_le_bytes());
        // loadpointer 0, text_ptr; callstd 6
        main_bytes.extend_from_slice(&[0x0F, 0x00]);
        main_bytes.extend_from_slice(&text_ptr.to_le_bytes());
        main_bytes.extend_from_slice(&[0x09, cfg.msgbox_callstd]);
        // setflag 0x0800
        main_bytes.extend_from_slice(&[0x29, 0x00, 0x08]);
        // applymovement 1, move_ptr; waitmovement 1
        main_bytes.extend_from_slice(&[0x4F, 0x01, 0x00]);
        main_bytes.extend_from_slice(&move_ptr.to_le_bytes());
        main_bytes.extend_from_slice(&[0x51, 0x01, 0x00]);
        // warp bank=0, map=2, warp_id=0xFF, x=5, y=9
        main_bytes.extend_from_slice(&[0x39, 0x00, 0x02, 0xFF, 0x05, 0x00, 0x09, 0x00]);
        // trainerbattle 3, trainer=42, reserved=0, defeat_ptr=empty_ptr
        main_bytes.extend_from_slice(&[0x5C, 0x03, 0x2A, 0x00, 0x00, 0x00]);
        main_bytes.extend_from_slice(&empty_ptr.to_le_bytes());
        // call sub
        main_bytes.push(0x04);
        main_bytes.extend_from_slice(&sub_ptr.to_le_bytes());
        // RawOp passthrough: playse 0x0015 (opcode 0x2F, 2 arg bytes) + closemessage (0x68, 0 args)
        main_bytes.extend_from_slice(&[0x2F, 0x15, 0x00]);
        main_bytes.push(0x68);
        main_bytes.push(0x6C); // release
        main_bytes.push(0x02); // end
        base_rom[main_offset..main_offset + main_bytes.len()].copy_from_slice(&main_bytes);

        let decoded = disassemble_script(&base_rom, main_offset, &cfg).expect("disassemble");
        assert_eq!(decoded.entry, "main");
        assert_eq!(decoded.blocks.len(), 2);
        assert_eq!(decoded.blocks[0].ops[0], ScriptOp::LockPlayer);
        assert_eq!(decoded.blocks[0].ops[1], ScriptOp::FacePlayer);
        assert!(matches!(
            decoded.blocks[0].ops[2],
            ScriptOp::BranchIf {
                condition: BranchCondition::FlagSet { .. },
                ..
            }
        ));
        assert!(matches!(
            decoded.blocks[0].ops[3],
            ScriptOp::BranchIf {
                condition: BranchCondition::VarGreaterOrEqual { value: 3, .. },
                ..
            }
        ));
        assert_eq!(
            decoded.blocks[0].ops[4],
            ScriptOp::Message {
                text: "Hello world!".to_string()
            }
        );
        assert_eq!(
            decoded.blocks[0].ops[6],
            ScriptOp::MoveActor {
                actor: "actors:1".to_string(),
                steps: vec![
                    MovementStep {
                        direction: Direction::Left,
                        count: 2
                    },
                    MovementStep {
                        direction: Direction::Up,
                        count: 1
                    },
                    MovementStep {
                        direction: Direction::Down,
                        count: 1
                    },
                    MovementStep {
                        direction: Direction::Right,
                        count: 1
                    },
                ],
            }
        );
        assert_eq!(
            decoded.blocks[0].ops[7],
            ScriptOp::Warp {
                map_ref: "maps:0:2".to_string(),
                x: 5,
                y: 9,
                direction: None,
            }
        );
        assert_eq!(
            decoded.blocks[0].ops[8],
            ScriptOp::StartTrainerBattle {
                trainer_ref: "trainers:42".to_string()
            }
        );
        assert!(decoded.blocks[0].ops.contains(&ScriptOp::RawOp {
            opcode: 0x2F,
            args: vec![0x15, 0x00]
        }));
        assert!(decoded.blocks[0].ops.contains(&ScriptOp::RawOp {
            opcode: 0x68,
            args: Vec::new()
        }));

        // Compile into free space (0x1000..0x1800) and verify relocated round-trip.
        let ranges = [FreeSpaceRange {
            start: 0x1000,
            end: 0x1800,
            fill_byte: 0xFF,
            guard_bytes: 16,
        }];
        let mut rom = base_rom.clone();
        let mut session = AllocationSession::new(&base_rom, &rom, &ranges);
        let compiled = compile_script(&decoded, &mut session, &cfg).expect("compile script");
        assert!(compiled.entry_offset >= 0x1000 && compiled.entry_offset < 0x1800);
        assert_eq!(compiled.entry_offset % 4, 0);
        assert_eq!(
            decode_gba_rom_ptr(compiled.entry_ptr),
            Some(compiled.entry_offset)
        );
        apply_patches(&mut rom, &compiled.patches);
        assert!(
            compiled.patches[0]
                .bytes
                .windows(6)
                .any(|w| w == [0x0A, 0x0A, 0x09, 0x08, 0x0B, 0xFE]),
            "compiled movement pool must emit Gen 3 walk bytes 0x08..=0x0B"
        );

        let redecoded =
            disassemble_script(&rom, compiled.entry_offset, &cfg).expect("re-disassemble");
        assert_eq!(redecoded.blocks.len(), decoded.blocks.len());
        let normalize = |program: &ScriptProgram| -> Vec<Vec<ScriptOp>> {
            let remap = |label: &str| {
                if label == "main" {
                    "main".to_string()
                } else {
                    "sub".to_string()
                }
            };
            program
                .blocks
                .iter()
                .map(|b| {
                    b.ops
                        .iter()
                        .map(|op| match op {
                            ScriptOp::Jump { target } => ScriptOp::Jump {
                                target: remap(target),
                            },
                            ScriptOp::Call { target } => ScriptOp::Call {
                                target: remap(target),
                            },
                            ScriptOp::BranchIf { condition, target } => ScriptOp::BranchIf {
                                condition: condition.clone(),
                                target: remap(target),
                            },
                            other => other.clone(),
                        })
                        .collect()
                })
                .collect()
        };
        assert_eq!(normalize(&redecoded), normalize(&decoded));
    }

    #[test]
    fn disassembler_handles_cyclic_scripts_and_fails_closed_on_limits_and_truncation() {
        let cfg = Gen3ScriptConfig::default();
        let mut rom = vec![0xFFu8; 0x1000];

        // Cyclic self-loop at 0x0100: lock; goto 0x0800_0100
        let loop_ptr = encode_gba_rom_ptr(0x0100).expect("loop ptr");
        rom[0x0100] = 0x6A;
        rom[0x0101] = 0x05;
        rom[0x0102..0x0106].copy_from_slice(&loop_ptr.to_le_bytes());

        let cyclic = disassemble_script(&rom, 0x0100, &cfg).expect("cyclic script terminates");
        assert_eq!(cyclic.blocks.len(), 1);
        assert_eq!(
            cyclic.blocks[0].ops,
            vec![
                ScriptOp::LockPlayer,
                ScriptOp::Jump {
                    target: "main".to_string()
                }
            ]
        );

        // Op-count limit (> 512 ops): 513 nops + end at 0x0200
        for b in &mut rom[0x0200..0x0200 + 513] {
            *b = 0x00;
        }
        rom[0x0200 + 513] = 0x02;
        let limit_err =
            disassemble_script(&rom, 0x0200, &cfg).expect_err("reject script over 512 ops");
        assert_eq!(limit_err[0].code, "SCRIPT_OP_LIMIT_EXCEEDED");

        // Call depth limit with small custom max_depth = 2: 0x0500 -> call 0x0510 -> call 0x0520 -> call 0x0530
        let mut shallow = cfg.clone();
        shallow.max_depth = 2;
        for (idx, off) in [0x0500usize, 0x0510, 0x0520].iter().enumerate() {
            let next_ptr = encode_gba_rom_ptr(0x0510 + idx * 0x10).expect("next ptr");
            rom[*off] = 0x04;
            rom[*off + 1..*off + 5].copy_from_slice(&next_ptr.to_le_bytes());
            rom[*off + 5] = 0x03;
        }
        rom[0x0530] = 0x03;
        let depth_err =
            disassemble_script(&rom, 0x0500, &shallow).expect_err("reject deep call chain");
        assert_eq!(depth_err[0].code, "SCRIPT_DEPTH_LIMIT_EXCEEDED");

        // Truncated stream: setflag (0x29) missing its 2-byte arg at end of ROM
        let truncated_rom = vec![0x6A, 0x29, 0x01];
        let trunc_err =
            disassemble_script(&truncated_rom, 0, &cfg).expect_err("reject truncated stream");
        assert_eq!(trunc_err[0].code, "TRUNCATED_SCRIPT_STREAM");

        // Invalid jump pointer (outside GBA ROM range)
        let bad_ptr_rom = vec![0x05, 0x00, 0x00, 0x00, 0x00];
        let ptr_err =
            disassemble_script(&bad_ptr_rom, 0, &cfg).expect_err("reject invalid jump pointer");
        assert_eq!(ptr_err[0].code, "INVALID_SCRIPT_POINTER");

        // Unknown opcode width fails closed instead of guessing 0 operands
        let unknown_op_rom = vec![0x6A, 0xFD, 0x02];
        let unk_err =
            disassemble_script(&unknown_op_rom, 0, &cfg).expect_err("reject unknown opcode width");
        assert_eq!(unk_err[0].code, "UNKNOWN_SCRIPT_OPCODE");
        assert!(unk_err[0].suggested_fix.is_some());

        // Unknown trainerbattle kind fails closed instead of guessing operand width
        let unknown_tb_rom = vec![0x5C, 0xFF, 0x02];
        let tb_err = disassemble_script(&unknown_tb_rom, 0, &cfg)
            .expect_err("reject unknown trainerbattle kind");
        assert_eq!(tb_err[0].code, "UNSUPPORTED_TRAINERBATTLE_KIND");
        assert!(tb_err[0].suggested_fix.is_some());

        // Standalone or unmodeled OP_GOTO_IF fails closed instead of preserving stale absolute ptr
        let mut goto_if_rom = vec![0xFFu8; 0x0200];
        let target_ptr = encode_gba_rom_ptr(0x0100).expect("target ptr");
        goto_if_rom[0x0100] = 0x02; // end
                                    // Standalone goto_if 1, 0x0800_0100; end
        goto_if_rom[0x0020] = 0x06;
        goto_if_rom[0x0021] = 0x01;
        goto_if_rom[0x0022..0x0026].copy_from_slice(&target_ptr.to_le_bytes());
        goto_if_rom[0x0026] = 0x02;
        let standalone_err = disassemble_script(&goto_if_rom, 0x0020, &cfg)
            .expect_err("reject standalone goto_if with unrelocated pointer");
        assert_eq!(standalone_err[0].code, "UNRELOCATABLE_RAW_POINTER");
        assert!(standalone_err[0].suggested_fix.is_some());

        // Compare + unmodeled goto_if (COND_GT = 2) fails closed too
        goto_if_rom[0x0040..0x0045].copy_from_slice(&[0x21, 0x01, 0x40, 0x05, 0x00]);
        goto_if_rom[0x0045] = 0x06;
        goto_if_rom[0x0046] = 0x02; // GT (unmodeled)
        goto_if_rom[0x0047..0x004B].copy_from_slice(&target_ptr.to_le_bytes());
        goto_if_rom[0x004B] = 0x02;
        let unmodeled_err = disassemble_script(&goto_if_rom, 0x0040, &cfg)
            .expect_err("reject unmodeled goto_if condition");
        assert_eq!(unmodeled_err[0].code, "UNRELOCATABLE_RAW_POINTER");

        // Null message pointer in loadpointer 0, 0x00000000; callstd 6; end fails closed
        let null_msg_rom = vec![0x0F, 0x00, 0x00, 0x00, 0x00, 0x00, 0x09, 0x06, 0x02];
        let null_msg_err =
            disassemble_script(&null_msg_rom, 0, &cfg).expect_err("reject null message pointer");
        assert_eq!(null_msg_err[0].code, "INVALID_SCRIPT_POINTER");
        assert!(null_msg_err[0].suggested_fix.is_some());

        // Invalid movement pointer in applymovement; waitmovement; end fails closed
        let bad_mov_rom = vec![
            0x4F, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x51, 0x01, 0x00, 0x02,
        ];
        let bad_mov_err =
            disassemble_script(&bad_mov_rom, 0, &cfg).expect_err("reject invalid movement pointer");
        assert_eq!(bad_mov_err[0].code, "INVALID_SCRIPT_POINTER");
        assert!(bad_mov_err[0].suggested_fix.is_some());

        // Opcode 0x6E (yesnobox) has 2 u8 coordinate operands: 6E 02 00; setflag 0x0800; end
        let yesnobox_rom = vec![0x6E, 0x02, 0x00, 0x29, 0x00, 0x08, 0x02];
        let yesnobox_prog =
            disassemble_script(&yesnobox_rom, 0, &cfg).expect("disassemble yesnobox + setflag");
        assert_eq!(
            yesnobox_prog.blocks[0].ops,
            vec![
                ScriptOp::RawOp {
                    opcode: 0x6E,
                    args: vec![0x02, 0x00],
                },
                ScriptOp::SetFlag {
                    flag: "flags:0x0800".to_string(),
                },
                ScriptOp::End,
            ]
        );
    }

    #[test]
    fn compiler_reports_structured_diagnostics_for_unknown_verb_and_exhausted_free_space() {
        let cfg = Gen3ScriptConfig::default();
        let base_rom = vec![0xFFu8; 0x0200];
        let ranges = [FreeSpaceRange {
            start: 0x0100,
            end: 0x0120,
            fill_byte: 0xFF,
            guard_bytes: 0,
        }];

        let bad_verb_program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::Verb {
                        name: "summon_meteor".to_string(),
                        args: vec![ScriptArgValue::Int(9)],
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let verb_errs = compile_script(&bad_verb_program, &mut session, &cfg)
            .expect_err("reject unknown script verb");
        assert_eq!(verb_errs[0].code, "UNKNOWN_SCRIPT_VERB");
        assert!(verb_errs[0].suggested_fix.is_some());

        // Oversized message exhausts 32-byte free-space pool
        let big_msg_program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::Message {
                        text: "This message is definitely longer than thirty two bytes."
                            .to_string(),
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let space_errs = compile_script(&big_msg_program, &mut session, &cfg)
            .expect_err("reject when free space is exhausted");
        assert_eq!(space_errs[0].code, "FREE_SPACE_EXHAUSTED");
        assert!(space_errs[0].suggested_fix.is_some());

        // Unterminated Message-only block must fail closed before allocating or falling into pools
        let unterminated_program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![ScriptOp::Message {
                    text: "Hi!".to_string(),
                }],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let term_errs = compile_script(&unterminated_program, &mut session, &cfg)
            .expect_err("reject unterminated block before string pool");
        assert_eq!(term_errs[0].code, "UNTERMINATED_SCRIPT_BLOCK");
        assert_eq!(term_errs[0].field_path.as_deref(), Some("/blocks/0/ops"));
        assert!(term_errs[0].suggested_fix.is_some());
        assert!(
            session.allocations().is_empty(),
            "must not allocate free space when block termination check fails"
        );

        // Short RawOp (setflag 0x29 expects 2 arg bytes, got 0) must be rejected before emission
        let short_raw_program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::RawOp {
                        opcode: 0x29,
                        args: Vec::new(),
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let raw_errs = compile_script(&short_raw_program, &mut session, &cfg)
            .expect_err("reject RawOp with wrong operand length");
        assert_eq!(raw_errs[0].code, "INVALID_RAW_OP_ARGS");
        assert_eq!(
            raw_errs[0].field_path.as_deref(),
            Some("/blocks/0/ops/0/args")
        );
        assert!(raw_errs[0].suggested_fix.is_some());
        assert!(session.allocations().is_empty());

        // Unknown-width RawOp opcode (0xFD) must also be rejected consistently with disassembly
        let unknown_raw_program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::RawOp {
                        opcode: 0xFD,
                        args: Vec::new(),
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let unk_raw_errs = compile_script(&unknown_raw_program, &mut session, &cfg)
            .expect_err("reject RawOp with unknown opcode width");
        assert_eq!(unk_raw_errs[0].code, "UNKNOWN_SCRIPT_OPCODE");
        assert!(session.allocations().is_empty());

        // Pointer-bearing RawOp (goto_if 0x06) must be rejected instead of emitting raw absolute ptr
        let ptr_raw_program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::RawOp {
                        opcode: 0x06,
                        args: vec![1, 0, 0, 0, 0],
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let ptr_raw_errs = compile_script(&ptr_raw_program, &mut session, &cfg)
            .expect_err("reject pointer-bearing RawOp");
        assert_eq!(ptr_raw_errs[0].code, "UNRELOCATABLE_RAW_POINTER");
        assert!(ptr_raw_errs[0].suggested_fix.is_some());
        assert!(session.allocations().is_empty());

        // Warp with explicit direction must fail closed instead of silently discarding direction
        let dir_warp_program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::Warp {
                        map_ref: "maps:0:2".to_string(),
                        x: 5,
                        y: 9,
                        direction: Some(Direction::Down),
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let warp_errs = compile_script(&dir_warp_program, &mut session, &cfg)
            .expect_err("reject Warp with explicit direction");
        assert_eq!(warp_errs[0].code, "UNSUPPORTED_WARP_DIRECTION");
        assert_eq!(
            warp_errs[0].field_path.as_deref(),
            Some("/blocks/0/ops/0/direction")
        );
        assert!(warp_errs[0].suggested_fix.is_some());
        assert!(session.allocations().is_empty());

        // 1,024-char Message must fail closed before free-space allocation
        let long_msg_program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::Message {
                        text: "A".repeat(MAX_GEN3_TEXT_BYTES),
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let long_errs = compile_script(&long_msg_program, &mut session, &cfg)
            .expect_err("reject 1,024-char message before allocation");
        assert_eq!(long_errs[0].code, "SCRIPT_TEXT_TOO_LONG");
        assert_eq!(
            long_errs[0].field_path.as_deref(),
            Some("/blocks/0/ops/0/text")
        );
        assert!(long_errs[0].suggested_fix.is_some());
        assert!(session.allocations().is_empty());

        // RawOp 0x6E (yesnobox) with 0 args must be rejected with INVALID_RAW_OP_ARGS
        let short_yesnobox = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::RawOp {
                        opcode: 0x6E,
                        args: Vec::new(),
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let yesno_errs = compile_script(&short_yesnobox, &mut session, &cfg)
            .expect_err("reject yesnobox RawOp with 0 args");
        assert_eq!(yesno_errs[0].code, "INVALID_RAW_OP_ARGS");
        assert!(session.allocations().is_empty());

        // Variable ID outside Gen 3 save (0x4000..=0x40FF) / special (0x8000..=0x8015) ranges fails closed
        let bad_var_program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::BranchIf {
                        condition: BranchCondition::VarEquals {
                            var: "vars:0".to_string(),
                            value: 1,
                        },
                        target: "main".to_string(),
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let var_errs = compile_script(&bad_var_program, &mut session, &cfg)
            .expect_err("reject out-of-range Gen 3 var ID vars:0");
        assert_eq!(var_errs[0].code, "INVALID_SCRIPT_VAR");
        assert_eq!(
            var_errs[0].field_path.as_deref(),
            Some("/blocks/0/ops/0/condition/var")
        );
        assert!(var_errs[0].suggested_fix.is_some());
        assert!(session.allocations().is_empty());

        // Valid Gen 3 save var (0x4000) and special var (0x800D = VAR_RESULT) compile cleanly
        let ok_var_program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::BranchIf {
                        condition: BranchCondition::VarEquals {
                            var: "vars:0x4000".to_string(),
                            value: 1,
                        },
                        target: "main".to_string(),
                    },
                    ScriptOp::BranchIf {
                        condition: BranchCondition::VarEquals {
                            var: "vars:0x800D".to_string(),
                            value: 1,
                        },
                        target: "main".to_string(),
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        compile_script(&ok_var_program, &mut session, &cfg)
            .expect("accept valid Gen 3 save var 0x4000 and special var 0x800D");

        // Flag ID outside Gen 3 save (0x0001..=0x095F) / special (0x4000..=0x407F) ranges fails closed
        let bad_flag_program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::SetFlag {
                        flag: "flags:0xFFFF".to_string(),
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let flag_errs = compile_script(&bad_flag_program, &mut session, &cfg)
            .expect_err("reject out-of-range Gen 3 flag ID flags:0xFFFF");
        assert_eq!(flag_errs[0].code, "INVALID_SCRIPT_FLAG");
        assert_eq!(
            flag_errs[0].field_path.as_deref(),
            Some("/blocks/0/ops/0/flag")
        );
        assert!(flag_errs[0].suggested_fix.is_some());
        assert!(session.allocations().is_empty());

        // Valid Gen 3 save flag (0x0800) and special flag (0x4000) compile cleanly
        let ok_flag_program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::SetFlag {
                        flag: "flags:0x0800".to_string(),
                    },
                    ScriptOp::ClearFlag {
                        flag: "flags:0x4000".to_string(),
                    },
                    ScriptOp::BranchIf {
                        condition: BranchCondition::FlagSet {
                            flag: "flags:0x4000".to_string(),
                        },
                        target: "main".to_string(),
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        compile_script(&ok_flag_program, &mut session, &cfg)
            .expect("accept valid Gen 3 save flag 0x0800 and special flag 0x4000");

        // Var-bearing RawOp (setvar 0x16) with out-of-range var ID 0x0000 fails closed
        let bad_raw_var = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::RawOp {
                        opcode: 0x16,
                        args: vec![0x00, 0x00, 0x01, 0x00],
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let raw_var_errs = compile_script(&bad_raw_var, &mut session, &cfg)
            .expect_err("reject RawOp setvar with invalid var ID 0x0000");
        assert_eq!(raw_var_errs[0].code, "INVALID_SCRIPT_VAR");
        assert!(raw_var_errs[0].suggested_fix.is_some());
        assert!(session.allocations().is_empty());

        // Flag-bearing RawOp (setflag 0x29) with out-of-range flag ID 0xFFFF fails closed
        let bad_raw_flag = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::RawOp {
                        opcode: 0x29,
                        args: vec![0xFF, 0xFF],
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let raw_flag_errs = compile_script(&bad_raw_flag, &mut session, &cfg)
            .expect_err("reject RawOp setflag with invalid flag ID 0xFFFF");
        assert_eq!(raw_flag_errs[0].code, "INVALID_SCRIPT_FLAG");
        assert!(raw_flag_errs[0].suggested_fix.is_some());
        assert!(session.allocations().is_empty());

        // Huge movement step count (u16::MAX) fails closed with INVALID_MOVEMENT_STEPS before allocation
        let huge_move = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::MoveActor {
                        actor: "actors:1".to_string(),
                        steps: vec![MovementStep {
                            direction: Direction::Down,
                            count: u16::MAX,
                        }],
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let move_errs = compile_script(&huge_move, &mut session, &cfg)
            .expect_err("reject movement steps over 255 tiles");
        assert_eq!(move_errs[0].code, "INVALID_MOVEMENT_STEPS");
        assert_eq!(
            move_errs[0].field_path.as_deref(),
            Some("/blocks/0/ops/0/steps")
        );
        assert!(move_errs[0].suggested_fix.is_some());
        assert!(session.allocations().is_empty());

        // Out-of-range species ID (65535) and level (0) fail closed before allocation
        let bad_wild = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::StartWildEncounter {
                        species_ref: "species:65535".to_string(),
                        level: 5,
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let wild_errs = compile_script(&bad_wild, &mut session, &cfg)
            .expect_err("reject out-of-range species:65535");
        assert_eq!(wild_errs[0].code, "INVALID_ENTITY_REF");
        assert_eq!(
            wild_errs[0].field_path.as_deref(),
            Some("/blocks/0/ops/0/species_ref")
        );
        assert!(wild_errs[0].suggested_fix.is_some());
        assert!(session.allocations().is_empty());

        // Out-of-range trainer ID (65535) fails closed before allocation
        let bad_trainer = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::StartTrainerBattle {
                        trainer_ref: "trainers:65535".to_string(),
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let trainer_errs = compile_script(&bad_trainer, &mut session, &cfg)
            .expect_err("reject out-of-range trainers:65535");
        assert_eq!(trainer_errs[0].code, "INVALID_ENTITY_REF");
        assert_eq!(
            trainer_errs[0].field_path.as_deref(),
            Some("/blocks/0/ops/0/trainer_ref")
        );
        assert!(trainer_errs[0].suggested_fix.is_some());
        assert!(session.allocations().is_empty());

        // Valid wild species ID + level compiles cleanly
        let ok_wild = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::StartWildEncounter {
                        species_ref: "species:25".to_string(),
                        level: 12,
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        compile_script(&ok_wild, &mut session, &cfg).expect("accept valid species:25 at level 12");

        // RawOp setwildbattle (0xB6) with out-of-range species (0xFFFF) fails closed before allocation
        let bad_raw_wild = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::RawOp {
                        opcode: 0xB6,
                        args: vec![0xFF, 0xFF, 5, 0, 0],
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let raw_wild_errs = compile_script(&bad_raw_wild, &mut session, &cfg)
            .expect_err("reject RawOp setwildbattle with invalid species 0xFFFF");
        assert_eq!(raw_wild_errs[0].code, "INVALID_ENTITY_REF");
        assert!(raw_wild_errs[0].suggested_fix.is_some());
        assert!(session.allocations().is_empty());

        // RawOp setwildbattle (0xB6) with invalid level (0) fails closed before allocation
        let bad_raw_level = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::RawOp {
                        opcode: 0xB6,
                        args: vec![25, 0, 0, 0, 0],
                    },
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        let mut session = AllocationSession::new(&base_rom, &base_rom, &ranges);
        let raw_lvl_errs = compile_script(&bad_raw_level, &mut session, &cfg)
            .expect_err("reject RawOp setwildbattle with level 0");
        assert_eq!(raw_lvl_errs[0].code, "INVALID_SCRIPT_OPERAND");
        assert!(session.allocations().is_empty());
    }

    #[test]
    fn gen3_adapter_advertises_declarative_script_verbs() {
        let adapter = Gen3Adapter::builtin_emerald().expect("load builtin emerald profile");
        let verbs = adapter.script_verbs();
        assert!(!verbs.is_empty(), "expected Gen3Adapter to advertise verbs");
        for required in [
            "lock_player",
            "release_player",
            "face_player",
            "message",
            "set_flag",
            "clear_flag",
            "branch_if",
            "jump",
            "call",
            "return",
            "end",
            "move_actor",
            "warp",
            "start_trainer_battle",
        ] {
            let desc = verbs
                .iter()
                .find(|v| v.name == required)
                .unwrap_or_else(|| panic!("missing verb '{required}'"));
            assert!(desc.available, "verb '{required}' should be available");
        }

        let program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::LockPlayer,
                    ScriptOp::Message {
                        text: "Hi!".to_string(),
                    },
                    ScriptOp::ReleasePlayer,
                    ScriptOp::End,
                ],
            }],
            metadata: BTreeMap::new(),
        };
        assert!(validate_script_program(&program, &verbs).is_empty());
    }
}
