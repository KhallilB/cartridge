//! Game-agnostic event-script IR, verb discovery, and structural validation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::game::{AuthoringDiagnostic, DiagnosticSeverity};
use super::map_look::Direction;

fn default_one() -> u16 {
    1
}

fn default_true() -> bool {
    true
}

/// A structured, game-agnostic event script composed of labeled blocks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptProgram {
    pub entry: String,
    pub blocks: Vec<ScriptBlock>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, String>,
}

/// One labeled sequence of operations within a [`ScriptProgram`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptBlock {
    pub label: String,
    pub ops: Vec<ScriptOp>,
}

/// Condition evaluated by [`ScriptOp::BranchIf`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BranchCondition {
    FlagSet { flag: String },
    FlagClear { flag: String },
    VarEquals { var: String, value: i64 },
    VarNotEquals { var: String, value: i64 },
    VarLessThan { var: String, value: i64 },
    VarGreaterOrEqual { var: String, value: i64 },
}

/// One directional step inside [`ScriptOp::MoveActor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovementStep {
    pub direction: Direction,
    #[serde(default = "default_one")]
    pub count: u16,
}

/// Core game-agnostic script operations plus adapter verbs and lossless `RawOp`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ScriptOp {
    LockPlayer,
    ReleasePlayer,
    FacePlayer,
    Message {
        text: String,
    },
    SetFlag {
        flag: String,
    },
    ClearFlag {
        flag: String,
    },
    Jump {
        target: String,
    },
    Call {
        target: String,
    },
    BranchIf {
        condition: BranchCondition,
        target: String,
    },
    Return,
    End,
    MoveActor {
        actor: String,
        steps: Vec<MovementStep>,
    },
    Warp {
        map_ref: String,
        x: u16,
        y: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        direction: Option<Direction>,
    },
    StartTrainerBattle {
        trainer_ref: String,
    },
    StartWildEncounter {
        species_ref: String,
        level: u16,
    },
    Verb {
        name: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args: Vec<ScriptArgValue>,
    },
    /// Lossless escape hatch for adapter-specific opcodes not yet modeled in IR.
    RawOp {
        opcode: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args: Vec<u8>,
    },
}

impl ScriptOp {
    /// Canonical verb name for adapter availability checks; `None` for `RawOp`.
    pub fn verb_name(&self) -> Option<&str> {
        match self {
            Self::LockPlayer => Some("lock_player"),
            Self::ReleasePlayer => Some("release_player"),
            Self::FacePlayer => Some("face_player"),
            Self::Message { .. } => Some("message"),
            Self::SetFlag { .. } => Some("set_flag"),
            Self::ClearFlag { .. } => Some("clear_flag"),
            Self::Jump { .. } => Some("jump"),
            Self::Call { .. } => Some("call"),
            Self::BranchIf { .. } => Some("branch_if"),
            Self::Return => Some("return"),
            Self::End => Some("end"),
            Self::MoveActor { .. } => Some("move_actor"),
            Self::Warp { .. } => Some("warp"),
            Self::StartTrainerBattle { .. } => Some("start_trainer_battle"),
            Self::StartWildEncounter { .. } => Some("start_wild_encounter"),
            Self::Verb { name, .. } => Some(name.as_str()),
            Self::RawOp { .. } => None,
        }
    }
}

/// Expected parameter type advertised by a [`ScriptVerbDescriptor`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScriptParamType {
    Bool,
    Int,
    Text,
    Label,
    EntityRef { target_schema: String },
    Flag,
    Direction,
    Bytes,
}

impl ScriptParamType {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::Int => "int",
            Self::Text => "text",
            Self::Label => "label",
            Self::EntityRef { .. } => "entity_ref",
            Self::Flag => "flag",
            Self::Direction => "direction",
            Self::Bytes => "bytes",
        }
    }
}

/// Typed argument value passed to [`ScriptOp::Verb`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ScriptArgValue {
    Bool(bool),
    Int(i64),
    Text(String),
    Label(String),
    EntityRef(String),
    Flag(String),
    Direction(Direction),
    Bytes(Vec<u8>),
}

impl ScriptArgValue {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::Text(_) => "text",
            Self::Label(_) => "label",
            Self::EntityRef(_) => "entity_ref",
            Self::Flag(_) => "flag",
            Self::Direction(_) => "direction",
            Self::Bytes(_) => "bytes",
        }
    }

    pub fn matches_type(&self, expected: &ScriptParamType) -> bool {
        matches!(
            (self, expected),
            (Self::Bool(_), ScriptParamType::Bool)
                | (Self::Int(_), ScriptParamType::Int)
                | (Self::Text(_), ScriptParamType::Text)
                | (Self::Label(_), ScriptParamType::Label)
                | (Self::EntityRef(_), ScriptParamType::EntityRef { .. })
                | (Self::Flag(_), ScriptParamType::Flag)
                | (Self::Direction(_), ScriptParamType::Direction)
                | (Self::Bytes(_), ScriptParamType::Bytes)
        )
    }
}

/// One positional parameter in a [`ScriptVerbDescriptor`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptParamDescriptor {
    pub name: String,
    pub param_type: ScriptParamType,
    #[serde(default = "default_true")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Adapter-advertised script verb metadata for discovery and validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptVerbDescriptor {
    pub name: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<ScriptParamDescriptor>,
    pub available: bool,
}

#[derive(Clone, Copy)]
struct OpLocation<'a> {
    block_idx: usize,
    block_label: &'a str,
    op_idx: usize,
}

impl<'a> OpLocation<'a> {
    fn op_path(self) -> String {
        format!("/blocks/{}/ops/{}", self.block_idx, self.op_idx)
    }

    fn base_constraints(self) -> BTreeMap<String, String> {
        BTreeMap::from([
            ("block".to_string(), self.block_label.to_string()),
            ("op_index".to_string(), self.op_idx.to_string()),
        ])
    }
}

fn script_error(
    code: &str,
    resource_ref: Option<String>,
    field_path: String,
    message: String,
    constraints: BTreeMap<String, String>,
    suggested_fix: impl Into<String>,
) -> AuthoringDiagnostic {
    AuthoringDiagnostic {
        code: code.to_string(),
        severity: DiagnosticSeverity::Error,
        resource_ref,
        field_path: Some(field_path),
        message,
        constraints,
        suggested_fix: Some(suggested_fix.into()),
    }
}

fn push_undefined_label(
    diagnostics: &mut Vec<AuthoringDiagnostic>,
    loc: OpLocation<'_>,
    field_path: String,
    target: &str,
    labels: &BTreeMap<&str, usize>,
) {
    let available = labels.keys().copied().collect::<Vec<_>>().join(", ");
    let fix = if let Some(first) = labels.keys().next() {
        format!("Define a block labeled '{target}' or target an existing label such as '{first}'.")
    } else {
        format!("Define a block labeled '{target}'.")
    };
    let mut constraints = loc.base_constraints();
    constraints.insert("target".to_string(), target.to_string());
    constraints.insert("available_labels".to_string(), available);
    diagnostics.push(script_error(
        "UNDEFINED_LABEL",
        Some(loc.block_label.to_string()),
        field_path,
        format!(
            "block '{}' op {}: references undefined label '{target}'",
            loc.block_label, loc.op_idx
        ),
        constraints,
        fix,
    ));
}

fn push_unavailable_verb(
    diagnostics: &mut Vec<AuthoringDiagnostic>,
    loc: OpLocation<'_>,
    name: &str,
) {
    let mut constraints = loc.base_constraints();
    constraints.insert("verb".to_string(), name.to_string());
    diagnostics.push(script_error(
        "UNAVAILABLE_SCRIPT_VERB",
        Some(loc.block_label.to_string()),
        loc.op_path(),
        format!(
            "block '{}' op {}: script verb '{name}' is unavailable on this adapter",
            loc.block_label, loc.op_idx
        ),
        constraints,
        "Replace this operation with an available verb or switch to an adapter that supports it.",
    ));
}

fn validate_verb_call(
    loc: OpLocation<'_>,
    name: &str,
    args: &[ScriptArgValue],
    labels: &BTreeMap<&str, usize>,
    verb_map: &BTreeMap<&str, &ScriptVerbDescriptor>,
    diagnostics: &mut Vec<AuthoringDiagnostic>,
) {
    let op_path = loc.op_path();
    let Some(desc) = verb_map.get(name) else {
        let mut constraints = loc.base_constraints();
        constraints.insert("verb".to_string(), name.to_string());
        diagnostics.push(script_error(
            "UNKNOWN_SCRIPT_VERB",
            Some(loc.block_label.to_string()),
            op_path,
            format!(
                "block '{}' op {}: unknown script verb '{name}'",
                loc.block_label, loc.op_idx
            ),
            constraints,
            "Use a verb advertised by the active adapter's script_verbs() or emit a RawOp.",
        ));
        return;
    };

    if !desc.available {
        push_unavailable_verb(diagnostics, loc, name);
        return;
    }

    let min_args = desc
        .params
        .iter()
        .rposition(|p| p.required)
        .map_or(0, |idx| idx + 1);
    let max_args = desc.params.len();
    if args.len() < min_args || args.len() > max_args {
        let mut constraints = loc.base_constraints();
        constraints.insert("verb".to_string(), name.to_string());
        constraints.insert("expected_min".to_string(), min_args.to_string());
        constraints.insert("expected_max".to_string(), max_args.to_string());
        constraints.insert("actual".to_string(), args.len().to_string());
        diagnostics.push(script_error(
            "INVALID_VERB_ARITY",
            Some(loc.block_label.to_string()),
            op_path.clone(),
            format!(
                "block '{}' op {}: verb '{name}' expects {min_args}..={max_args} argument(s), got {}",
                loc.block_label,
                loc.op_idx,
                args.len()
            ),
            constraints,
            format!("Pass between {min_args} and {max_args} argument(s) to '{name}'."),
        ));
    }

    for (arg_idx, (arg, param)) in args.iter().zip(desc.params.iter()).enumerate() {
        let arg_path = format!("{op_path}/args/{arg_idx}");
        if !arg.matches_type(&param.param_type) {
            let mut constraints = loc.base_constraints();
            constraints.insert("verb".to_string(), name.to_string());
            constraints.insert("param".to_string(), param.name.clone());
            constraints.insert(
                "expected_type".to_string(),
                param.param_type.kind_name().to_string(),
            );
            constraints.insert("actual_type".to_string(), arg.kind_name().to_string());
            diagnostics.push(script_error(
                "INVALID_VERB_ARG_TYPE",
                Some(loc.block_label.to_string()),
                arg_path,
                format!(
                    "block '{}' op {}: verb '{name}' argument '{}' (index {arg_idx}) expects '{}', got '{}'",
                    loc.block_label,
                    loc.op_idx,
                    param.name,
                    param.param_type.kind_name(),
                    arg.kind_name()
                ),
                constraints,
                format!(
                    "Provide a '{}' value for argument '{}' of '{name}'.",
                    param.param_type.kind_name(),
                    param.name
                ),
            ));
        } else if matches!(param.param_type, ScriptParamType::Label) {
            if let ScriptArgValue::Label(target) = arg {
                if !labels.contains_key(target.as_str()) {
                    push_undefined_label(diagnostics, loc, arg_path, target, labels);
                }
            }
        }
    }
}

/// Validates block labels, entry target, jump/branch references, and verb calls in one pass.
pub fn validate_script_program(
    program: &ScriptProgram,
    verbs: &[ScriptVerbDescriptor],
) -> Vec<AuthoringDiagnostic> {
    let mut diagnostics = Vec::new();
    let mut labels: BTreeMap<&str, usize> = BTreeMap::new();

    for (block_idx, block) in program.blocks.iter().enumerate() {
        let label = block.label.as_str();
        if label.trim().is_empty() {
            diagnostics.push(script_error(
                "EMPTY_BLOCK_LABEL",
                None,
                format!("/blocks/{block_idx}/label"),
                format!("block {block_idx} has an empty label"),
                BTreeMap::from([("block_index".to_string(), block_idx.to_string())]),
                "Assign a non-empty unique label to this script block.",
            ));
            continue;
        }
        if let Some(&first_idx) = labels.get(label) {
            diagnostics.push(script_error(
                "DUPLICATE_BLOCK_LABEL",
                Some(label.to_string()),
                format!("/blocks/{block_idx}/label"),
                format!(
                    "block {block_idx} redeclares label '{label}' (already defined at block {first_idx})"
                ),
                BTreeMap::from([
                    ("label".to_string(), label.to_string()),
                    ("first_block_index".to_string(), first_idx.to_string()),
                    ("duplicate_block_index".to_string(), block_idx.to_string()),
                ]),
                format!("Rename block {block_idx} to a unique label or merge it into '{label}'."),
            ));
        } else {
            labels.insert(label, block_idx);
        }
    }

    if program.entry.trim().is_empty() || !labels.contains_key(program.entry.as_str()) {
        let available = labels.keys().copied().collect::<Vec<_>>().join(", ");
        let fix = if let Some(first) = labels.keys().next() {
            format!(
                "Set entry to an existing block label such as '{first}', or add a block labeled '{}'.",
                program.entry
            )
        } else {
            format!("Add a script block labeled '{}'.", program.entry)
        };
        diagnostics.push(script_error(
            "MISSING_ENTRY_LABEL",
            Some(program.entry.clone()),
            "/entry".to_string(),
            format!(
                "entry label '{}' does not match any block in this script",
                program.entry
            ),
            BTreeMap::from([
                ("entry".to_string(), program.entry.clone()),
                ("available_labels".to_string(), available),
            ]),
            fix,
        ));
    }

    let verb_map: BTreeMap<&str, &ScriptVerbDescriptor> =
        verbs.iter().map(|v| (v.name.as_str(), v)).collect();

    for (block_idx, block) in program.blocks.iter().enumerate() {
        for (op_idx, op) in block.ops.iter().enumerate() {
            let loc = OpLocation {
                block_idx,
                block_label: &block.label,
                op_idx,
            };
            match op {
                ScriptOp::Jump { target }
                | ScriptOp::Call { target }
                | ScriptOp::BranchIf { target, .. } => {
                    if !labels.contains_key(target.as_str()) {
                        push_undefined_label(
                            &mut diagnostics,
                            loc,
                            format!("{}/target", loc.op_path()),
                            target,
                            &labels,
                        );
                    }
                }
                ScriptOp::Verb { name, args } => {
                    validate_verb_call(loc, name, args, &labels, &verb_map, &mut diagnostics);
                    continue;
                }
                ScriptOp::RawOp { .. } => continue,
                _ => {}
            }

            if let Some(name) = op.verb_name() {
                if let Some(desc) = verb_map.get(name) {
                    if !desc.available {
                        push_unavailable_verb(&mut diagnostics, loc, name);
                    }
                }
            }
        }
    }

    diagnostics
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_verbs() -> Vec<ScriptVerbDescriptor> {
        vec![
            ScriptVerbDescriptor {
                name: "play_sound".to_string(),
                summary: "Play a sound effect".to_string(),
                params: vec![
                    ScriptParamDescriptor {
                        name: "sfx".to_string(),
                        param_type: ScriptParamType::EntityRef {
                            target_schema: "sfx".to_string(),
                        },
                        required: true,
                        description: Some("Sound effect reference".to_string()),
                    },
                    ScriptParamDescriptor {
                        name: "volume".to_string(),
                        param_type: ScriptParamType::Int,
                        required: false,
                        description: None,
                    },
                ],
                available: true,
            },
            ScriptVerbDescriptor {
                name: "jump_if_badge".to_string(),
                summary: "Jump to a label if a badge is held".to_string(),
                params: vec![
                    ScriptParamDescriptor {
                        name: "badge_id".to_string(),
                        param_type: ScriptParamType::Int,
                        required: true,
                        description: None,
                    },
                    ScriptParamDescriptor {
                        name: "target".to_string(),
                        param_type: ScriptParamType::Label,
                        required: true,
                        description: None,
                    },
                ],
                available: true,
            },
            ScriptVerbDescriptor {
                name: "weather_override".to_string(),
                summary: "Override map weather".to_string(),
                params: vec![ScriptParamDescriptor {
                    name: "kind".to_string(),
                    param_type: ScriptParamType::Text,
                    required: true,
                    description: None,
                }],
                available: false,
            },
        ]
    }

    fn valid_program() -> ScriptProgram {
        ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![
                ScriptBlock {
                    label: "main".to_string(),
                    ops: vec![
                        ScriptOp::LockPlayer,
                        ScriptOp::FacePlayer,
                        ScriptOp::BranchIf {
                            condition: BranchCondition::FlagSet {
                                flag: "FLAG_MET_RIVAL".to_string(),
                            },
                            target: "rematch".to_string(),
                        },
                        ScriptOp::Message {
                            text: "Ready for a match?".to_string(),
                        },
                        ScriptOp::SetFlag {
                            flag: "FLAG_MET_RIVAL".to_string(),
                        },
                        ScriptOp::MoveActor {
                            actor: "npc.rival".to_string(),
                            steps: vec![MovementStep {
                                direction: Direction::Left,
                                count: 2,
                            }],
                        },
                        ScriptOp::StartTrainerBattle {
                            trainer_ref: "trainers:42".to_string(),
                        },
                        ScriptOp::Verb {
                            name: "play_sound".to_string(),
                            args: vec![ScriptArgValue::EntityRef("sfx:7".to_string())],
                        },
                        ScriptOp::RawOp {
                            opcode: 0x00FE,
                            args: vec![0x01, 0x00, 0xFF, 0x7A],
                        },
                        ScriptOp::ReleasePlayer,
                        ScriptOp::End,
                    ],
                },
                ScriptBlock {
                    label: "rematch".to_string(),
                    ops: vec![
                        ScriptOp::StartWildEncounter {
                            species_ref: "species:1".to_string(),
                            level: 5,
                        },
                        ScriptOp::Warp {
                            map_ref: "maps:0:1".to_string(),
                            x: 4,
                            y: 7,
                            direction: Some(Direction::Down),
                        },
                        ScriptOp::ClearFlag {
                            flag: "FLAG_MET_RIVAL".to_string(),
                        },
                        ScriptOp::Call {
                            target: "cleanup".to_string(),
                        },
                        ScriptOp::Jump {
                            target: "cleanup".to_string(),
                        },
                    ],
                },
                ScriptBlock {
                    label: "cleanup".to_string(),
                    ops: vec![ScriptOp::Return],
                },
            ],
            metadata: BTreeMap::from([("author".to_string(), "test".to_string())]),
        }
    }

    #[test]
    fn script_ir_and_verb_descriptors_round_trip_as_json_preserving_raw_op() {
        let program = valid_program();
        let json = serde_json::to_string(&program).expect("serialize script program");
        let back: ScriptProgram = serde_json::from_str(&json).expect("deserialize script program");
        assert_eq!(back, program);

        assert!(json.contains(r#""op":"lock_player""#));
        assert!(json.contains(r#""op":"raw_op""#));
        assert!(json.contains(r#""opcode":254"#));
        assert!(json.contains(r#""args":[1,0,255,122]"#));

        let verbs = sample_verbs();
        let verbs_json = serde_json::to_string(&verbs).expect("serialize verbs");
        let verbs_back: Vec<ScriptVerbDescriptor> =
            serde_json::from_str(&verbs_json).expect("deserialize verbs");
        assert_eq!(verbs_back, verbs);
    }

    #[test]
    fn valid_script_program_passes_validation_with_no_diagnostics() {
        let diagnostics = validate_script_program(&valid_program(), &sample_verbs());
        assert!(
            diagnostics.is_empty(),
            "expected no diagnostics, got {diagnostics:?}"
        );
    }

    #[test]
    fn validator_rejects_duplicate_labels_and_missing_entry() {
        let program = ScriptProgram {
            entry: "nonexistent".to_string(),
            blocks: vec![
                ScriptBlock {
                    label: "intro".to_string(),
                    ops: vec![ScriptOp::End],
                },
                ScriptBlock {
                    label: "intro".to_string(),
                    ops: vec![ScriptOp::End],
                },
            ],
            metadata: BTreeMap::new(),
        };

        let diags = validate_script_program(&program, &[]);
        assert_eq!(diags.len(), 2, "got {diags:?}");

        let dup = diags
            .iter()
            .find(|d| d.code == "DUPLICATE_BLOCK_LABEL")
            .expect("duplicate block label diagnostic");
        assert_eq!(dup.severity, DiagnosticSeverity::Error);
        assert_eq!(dup.field_path.as_deref(), Some("/blocks/1/label"));
        assert_eq!(dup.resource_ref.as_deref(), Some("intro"));
        assert!(dup.suggested_fix.is_some());

        let missing = diags
            .iter()
            .find(|d| d.code == "MISSING_ENTRY_LABEL")
            .expect("missing entry diagnostic");
        assert_eq!(missing.severity, DiagnosticSeverity::Error);
        assert_eq!(missing.field_path.as_deref(), Some("/entry"));
        assert!(missing.suggested_fix.is_some());
    }

    #[test]
    fn validator_rejects_undefined_jump_call_branch_and_verb_label_targets() {
        let program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::Jump {
                        target: "ghost_jump".to_string(),
                    },
                    ScriptOp::Call {
                        target: "ghost_call".to_string(),
                    },
                    ScriptOp::BranchIf {
                        condition: BranchCondition::VarEquals {
                            var: "VAR_STAGE".to_string(),
                            value: 1,
                        },
                        target: "ghost_branch".to_string(),
                    },
                    ScriptOp::Verb {
                        name: "jump_if_badge".to_string(),
                        args: vec![
                            ScriptArgValue::Int(2),
                            ScriptArgValue::Label("ghost_verb_label".to_string()),
                        ],
                    },
                ],
            }],
            metadata: BTreeMap::new(),
        };

        let diags = validate_script_program(&program, &sample_verbs());
        assert_eq!(diags.len(), 4, "got {diags:?}");
        let paths: Vec<_> = diags
            .iter()
            .map(|d| (d.code.as_str(), d.field_path.as_deref()))
            .collect();
        assert_eq!(
            paths,
            vec![
                ("UNDEFINED_LABEL", Some("/blocks/0/ops/0/target")),
                ("UNDEFINED_LABEL", Some("/blocks/0/ops/1/target")),
                ("UNDEFINED_LABEL", Some("/blocks/0/ops/2/target")),
                ("UNDEFINED_LABEL", Some("/blocks/0/ops/3/args/1")),
            ]
        );
        assert!(diags.iter().all(|d| d.suggested_fix.is_some()));
    }

    #[test]
    fn validator_rejects_unknown_unavailable_wrong_arity_and_wrong_type_verbs() {
        let mut verbs = sample_verbs();
        verbs.push(ScriptVerbDescriptor {
            name: "start_trainer_battle".to_string(),
            summary: "Trainer battles".to_string(),
            params: Vec::new(),
            available: false,
        });

        let program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![ScriptBlock {
                label: "main".to_string(),
                ops: vec![
                    ScriptOp::Verb {
                        name: "no_such_verb".to_string(),
                        args: Vec::new(),
                    },
                    ScriptOp::Verb {
                        name: "weather_override".to_string(),
                        args: vec![ScriptArgValue::Text("rain".to_string())],
                    },
                    ScriptOp::Verb {
                        name: "play_sound".to_string(),
                        args: Vec::new(),
                    },
                    ScriptOp::Verb {
                        name: "play_sound".to_string(),
                        args: vec![ScriptArgValue::Int(7), ScriptArgValue::Bool(true)],
                    },
                    ScriptOp::StartTrainerBattle {
                        trainer_ref: "trainers:1".to_string(),
                    },
                ],
            }],
            metadata: BTreeMap::new(),
        };

        let diags = validate_script_program(&program, &verbs);
        let summary: Vec<_> = diags
            .iter()
            .map(|d| (d.code.as_str(), d.field_path.as_deref()))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("UNKNOWN_SCRIPT_VERB", Some("/blocks/0/ops/0")),
                ("UNAVAILABLE_SCRIPT_VERB", Some("/blocks/0/ops/1")),
                ("INVALID_VERB_ARITY", Some("/blocks/0/ops/2")),
                ("INVALID_VERB_ARG_TYPE", Some("/blocks/0/ops/3/args/0")),
                ("INVALID_VERB_ARG_TYPE", Some("/blocks/0/ops/3/args/1")),
                ("UNAVAILABLE_SCRIPT_VERB", Some("/blocks/0/ops/4")),
            ]
        );
        assert!(diags.iter().all(|d| d.suggested_fix.is_some()));
    }

    #[test]
    fn validator_rejects_empty_block_label_and_excess_verb_arity() {
        let program = ScriptProgram {
            entry: "main".to_string(),
            blocks: vec![
                ScriptBlock {
                    label: "main".to_string(),
                    ops: vec![ScriptOp::Verb {
                        name: "play_sound".to_string(),
                        args: vec![
                            ScriptArgValue::EntityRef("sfx:1".to_string()),
                            ScriptArgValue::Int(80),
                            ScriptArgValue::Bool(false),
                        ],
                    }],
                },
                ScriptBlock {
                    label: "   ".to_string(),
                    ops: vec![ScriptOp::End],
                },
            ],
            metadata: BTreeMap::new(),
        };

        let diags = validate_script_program(&program, &sample_verbs());
        let summary: Vec<_> = diags
            .iter()
            .map(|d| (d.code.as_str(), d.field_path.as_deref()))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("EMPTY_BLOCK_LABEL", Some("/blocks/1/label")),
                ("INVALID_VERB_ARITY", Some("/blocks/0/ops/0")),
            ]
        );
        assert!(diags.iter().all(|d| d.suggested_fix.is_some()));
    }

    #[test]
    fn game_adapter_default_script_verbs_is_empty() {
        use crate::sdk::{
            AdapterError, BytePatch, EntityId, EntityRecord, EntitySchema, EntitySummary,
            GameAdapter, ProfileMatch, RomHeader, StagedEdit,
        };

        struct MinimalAdapter;
        impl GameAdapter for MinimalAdapter {
            fn match_rom(&self, _: &RomHeader, _: &[u8]) -> ProfileMatch {
                ProfileMatch::DowngradedToLayer1 {
                    reason: "minimal".to_string(),
                }
            }
            fn schemas(&self) -> &[EntitySchema] {
                &[]
            }
            fn list_entities(&self, _: &[u8], s: &str) -> Result<Vec<EntitySummary>, AdapterError> {
                Err(AdapterError::UnknownSchema(s.to_string()))
            }
            fn read_entity(
                &self,
                _: &[u8],
                s: &str,
                _: &EntityId,
            ) -> Result<EntityRecord, AdapterError> {
                Err(AdapterError::UnknownSchema(s.to_string()))
            }
            fn stage_edit(&self, _: &[u8], e: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
                Err(AdapterError::UnknownSchema(e.schema_id.clone()))
            }
        }

        assert!(MinimalAdapter.script_verbs().is_empty());
    }
}
