use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde_json::{json, Value};

use super::*;
use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::homebrew_fixture::build_homebrew_rom;
use crate::mcp::gateway::{Caller, McpGateway};
use crate::mcp::protocol::JsonRpcRequest;
use crate::persistence::store::ProjectStore;
use crate::runtime::events::EventBus;
use crate::runtime::registry::{
    register_core_commands, CallerKind, CommandContext, CommandRegistry,
};
use crate::runtime::writer::ProjectWriter;
use crate::sdk::{
    AdapterError, AssetSpec, AuthoringDiagnostic, AuthoringMutation, BaseProvenance, BytePatch,
    CapabilityDescriptor, CapabilityKind, DiagnosticSeverity, EntityId, EntityRecord, EntitySchema,
    EntitySummary, FieldConstraints, FieldDescriptor, FieldDisplay, FieldType, FieldValue,
    GameAdapter, ProfileMatch, RomHeader, SchemaOperation, ScriptParamDescriptor, ScriptParamType,
    ScriptProgram, ScriptVerbDescriptor, StagedAuthoring, StagedEdit,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "cartridge-authoring-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const ASSET_OFFSET: usize = 0x200;
const SCRIPT_OFFSET: usize = 0x220;
const NPC_TABLE_OFFSET: usize = 0x240;
const NPC_SLOT_STRIDE: usize = 16;

/// Clean-room mock authoring adapter storing sprites, scripts, and NPCs in unused homebrew ROM bytes.
struct MockAuthoringAdapter {
    schemas: Vec<EntitySchema>,
    verbs: Vec<ScriptVerbDescriptor>,
    force_overlap: bool,
    fail_read_entity: bool,
}

impl MockAuthoringAdapter {
    fn new() -> Self {
        Self {
            schemas: vec![
                EntitySchema {
                    id: "sprites".into(),
                    label: "Sprites".into(),
                    fields: Vec::new(),
                    operations: vec![SchemaOperation::Read, SchemaOperation::Create],
                    creation_template: None,
                    members: None,
                },
                EntitySchema {
                    id: "scripts".into(),
                    label: "Scripts".into(),
                    fields: Vec::new(),
                    operations: vec![SchemaOperation::Read, SchemaOperation::Create],
                    creation_template: None,
                    members: None,
                },
                EntitySchema {
                    id: "npcs".into(),
                    label: "NPCs".into(),
                    fields: vec![
                        FieldDescriptor {
                            name: "tag".into(),
                            label: "Tag".into(),
                            field_type: FieldType::U8,
                            constraints: FieldConstraints {
                                min: Some(1),
                                max: Some(250),
                                readonly: false,
                            },
                            display: FieldDisplay::default(),
                        },
                        FieldDescriptor {
                            name: "x".into(),
                            label: "X".into(),
                            field_type: FieldType::U8,
                            constraints: FieldConstraints {
                                min: Some(0),
                                max: Some(63),
                                readonly: false,
                            },
                            display: FieldDisplay::default(),
                        },
                        FieldDescriptor {
                            name: "sprite".into(),
                            label: "Sprite".into(),
                            field_type: FieldType::EntityRef {
                                target_schema: "sprites".into(),
                            },
                            constraints: FieldConstraints::default(),
                            display: FieldDisplay::default(),
                        },
                        FieldDescriptor {
                            name: "script".into(),
                            label: "Script".into(),
                            field_type: FieldType::EntityRef {
                                target_schema: "scripts".into(),
                            },
                            constraints: FieldConstraints::default(),
                            display: FieldDisplay::default(),
                        },
                    ],
                    operations: vec![
                        SchemaOperation::Read,
                        SchemaOperation::Create,
                        SchemaOperation::Update,
                        SchemaOperation::Delete,
                    ],
                    creation_template: Some(BTreeMap::from([
                        ("tag".into(), FieldValue::U8(1)),
                        ("x".into(), FieldValue::U8(0)),
                    ])),
                    members: None,
                },
            ],
            verbs: vec![
                ScriptVerbDescriptor {
                    name: "play_chime".into(),
                    summary: "Play a short chime".into(),
                    params: vec![ScriptParamDescriptor {
                        name: "tone".into(),
                        param_type: ScriptParamType::Int,
                        required: true,
                        description: None,
                    }],
                    available: true,
                },
                ScriptVerbDescriptor {
                    name: "set_weather".into(),
                    summary: "Change weather".into(),
                    params: Vec::new(),
                    available: false,
                },
            ],
            force_overlap: false,
            fail_read_entity: false,
        }
    }

    fn overlapping() -> Self {
        let mut s = Self::new();
        s.force_overlap = true;
        s
    }

    fn failing_read() -> Self {
        let mut s = Self::new();
        s.fail_read_entity = true;
        s
    }

    fn read_npc_slot(rom: &[u8], slot: usize) -> Option<EntityRecord> {
        let base = NPC_TABLE_OFFSET.checked_add(slot.checked_mul(NPC_SLOT_STRIDE)?)?;
        let tag = *rom.get(base)?;
        if tag == 0 {
            return None;
        }
        let x = *rom.get(base + 1)?;
        let sprite_id = *rom.get(base + 2)?;
        let script_id = *rom.get(base + 3)?;
        Some(EntityRecord {
            schema_id: "npcs".into(),
            id: EntityId(slot.to_string()),
            fields: BTreeMap::from([
                ("tag".into(), FieldValue::U8(tag)),
                ("x".into(), FieldValue::U8(x)),
                (
                    "sprite".into(),
                    FieldValue::EntityRef(format!("sprites:{sprite_id}")),
                ),
                (
                    "script".into(),
                    FieldValue::EntityRef(format!("scripts:{script_id}")),
                ),
            ]),
        })
    }

    fn parse_ref_num(val: Option<&FieldValue>, prefix: &str) -> u8 {
        match val {
            Some(FieldValue::EntityRef(s)) => s
                .strip_prefix(prefix)
                .and_then(|n| n.parse::<u8>().ok())
                .unwrap_or(0),
            _ => 0,
        }
    }
}

impl GameAdapter for MockAuthoringAdapter {
    fn match_rom(&self, _header: &RomHeader, _rom: &[u8]) -> ProfileMatch {
        ProfileMatch::Matched {
            profile_id: "clean-room-authoring".into(),
            title: "Clean Room Authoring".into(),
            capabilities: vec![
                CapabilityDescriptor {
                    kind: CapabilityKind::EntityRead,
                    available: true,
                    reason: None,
                },
                CapabilityDescriptor {
                    kind: CapabilityKind::EntityEdit,
                    available: true,
                    reason: None,
                },
                CapabilityDescriptor {
                    kind: CapabilityKind::EntityCreate,
                    available: true,
                    reason: None,
                },
                CapabilityDescriptor {
                    kind: CapabilityKind::EntityDelete,
                    available: true,
                    reason: None,
                },
                CapabilityDescriptor {
                    kind: CapabilityKind::ScriptEdit,
                    available: true,
                    reason: None,
                },
                CapabilityDescriptor {
                    kind: CapabilityKind::AssetImport,
                    available: true,
                    reason: None,
                },
            ],
        }
    }

    fn schemas(&self) -> &[EntitySchema] {
        &self.schemas
    }

    fn list_entities(
        &self,
        rom: &[u8],
        schema_id: &str,
    ) -> Result<Vec<EntitySummary>, AdapterError> {
        if schema_id != "npcs" {
            return Ok(Vec::new());
        }
        if self.fail_read_entity {
            return Ok(vec![EntitySummary {
                id: "0".into(),
                label: "NPC 0".into(),
            }]);
        }
        let mut out = Vec::new();
        for slot in 0..4 {
            if let Some(rec) = Self::read_npc_slot(rom, slot) {
                out.push(EntitySummary {
                    id: rec.id,
                    label: format!("NPC {slot}"),
                });
            }
        }
        Ok(out)
    }

    fn read_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        if schema_id != "npcs" {
            return Err(AdapterError::UnknownSchema(schema_id.into()));
        }
        if self.fail_read_entity {
            return Err(AdapterError::CodecError("corrupt npc record".into()));
        }
        let slot: usize = id
            .as_str()
            .parse()
            .map_err(|_| AdapterError::UnknownEntity {
                schema_id: schema_id.into(),
                id: id.clone(),
            })?;
        Self::read_npc_slot(rom, slot).ok_or_else(|| AdapterError::UnknownEntity {
            schema_id: schema_id.into(),
            id: id.clone(),
        })
    }

    fn stage_edit(&self, _rom: &[u8], _edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        Ok(Vec::new())
    }

    fn validate_mutation(
        &self,
        _rom: &[u8],
        mutation: &AuthoringMutation,
        _base: Option<BaseProvenance<'_>>,
    ) -> Result<Vec<AuthoringDiagnostic>, AdapterError> {
        if mutation.schema_id() != "npcs" {
            return Err(AdapterError::UnknownSchema(mutation.schema_id().into()));
        }
        let mut diags = Vec::new();
        let fields = match mutation {
            AuthoringMutation::Create { fields, .. }
            | AuthoringMutation::Update {
                changes: fields, ..
            }
            | AuthoringMutation::Upsert { fields, .. } => Some(fields),
            AuthoringMutation::Delete { .. } => None,
        };
        if let Some(fields) = fields {
            if let Some(FieldValue::U8(x)) = fields.get("x") {
                if *x > 63 {
                    diags.push(AuthoringDiagnostic {
                        code: "FIELD_OUT_OF_RANGE".into(),
                        severity: DiagnosticSeverity::Error,
                        resource_ref: None,
                        field_path: Some("/fields/x".into()),
                        message: format!("x value {x} exceeds maximum 63"),
                        constraints: BTreeMap::from([
                            ("max".into(), "63".into()),
                            ("actual".into(), x.to_string()),
                        ]),
                        suggested_fix: Some("Set x to a value between 0 and 63.".into()),
                    });
                }
            }
            if let Some(FieldValue::U8(0)) = fields.get("tag") {
                diags.push(AuthoringDiagnostic {
                    code: "FIELD_OUT_OF_RANGE".into(),
                    severity: DiagnosticSeverity::Error,
                    resource_ref: None,
                    field_path: Some("/fields/tag".into()),
                    message: "tag must be at least 1".into(),
                    constraints: BTreeMap::from([("min".into(), "1".into())]),
                    suggested_fix: Some("Set tag to a value between 1 and 250.".into()),
                });
            }
        }
        Ok(diags)
    }

    fn stage_authoring_mutation(
        &self,
        rom: &[u8],
        mutation: &AuthoringMutation,
        _base: Option<BaseProvenance<'_>>,
    ) -> Result<StagedAuthoring, AdapterError> {
        match mutation {
            AuthoringMutation::Create { fields, .. } => {
                let slot = (0..4)
                    .find(|&s| Self::read_npc_slot(rom, s).is_none())
                    .ok_or_else(|| AdapterError::CodecError("no free npc slots".into()))?;
                let offset = if self.force_overlap {
                    ASSET_OFFSET
                } else {
                    NPC_TABLE_OFFSET + slot * NPC_SLOT_STRIDE
                };
                let tag = match fields.get("tag") {
                    Some(FieldValue::U8(v)) => *v,
                    _ => 1,
                };
                let x = match fields.get("x") {
                    Some(FieldValue::U8(v)) => *v,
                    _ => 0,
                };
                let sprite = Self::parse_ref_num(fields.get("sprite"), "sprites:");
                let script = Self::parse_ref_num(fields.get("script"), "scripts:");
                Ok(StagedAuthoring {
                    resolved_id: format!("npcs:{slot}"),
                    patches: vec![BytePatch {
                        offset,
                        bytes: vec![tag, x, sprite, script],
                    }],
                    diagnostics: Vec::new(),
                })
            }
            AuthoringMutation::Update { id, changes, .. } => {
                let slot: usize = id
                    .as_str()
                    .parse()
                    .map_err(|_| AdapterError::UnknownEntity {
                        schema_id: "npcs".into(),
                        id: id.clone(),
                    })?;
                let existing =
                    Self::read_npc_slot(rom, slot).ok_or_else(|| AdapterError::UnknownEntity {
                        schema_id: "npcs".into(),
                        id: id.clone(),
                    })?;
                let offset = NPC_TABLE_OFFSET + slot * NPC_SLOT_STRIDE;
                let tag = match changes.get("tag").or_else(|| existing.fields.get("tag")) {
                    Some(FieldValue::U8(v)) => *v,
                    _ => 1,
                };
                let x = match changes.get("x").or_else(|| existing.fields.get("x")) {
                    Some(FieldValue::U8(v)) => *v,
                    _ => 0,
                };
                let sprite = Self::parse_ref_num(
                    changes
                        .get("sprite")
                        .or_else(|| existing.fields.get("sprite")),
                    "sprites:",
                );
                let script = Self::parse_ref_num(
                    changes
                        .get("script")
                        .or_else(|| existing.fields.get("script")),
                    "scripts:",
                );
                Ok(StagedAuthoring {
                    resolved_id: format!("npcs:{slot}"),
                    patches: vec![BytePatch {
                        offset,
                        bytes: vec![tag, x, sprite, script],
                    }],
                    diagnostics: Vec::new(),
                })
            }
            AuthoringMutation::Delete { id, .. } => {
                let slot: usize = id
                    .as_str()
                    .parse()
                    .map_err(|_| AdapterError::UnknownEntity {
                        schema_id: "npcs".into(),
                        id: id.clone(),
                    })?;
                let offset = NPC_TABLE_OFFSET + slot * NPC_SLOT_STRIDE;
                Ok(StagedAuthoring {
                    resolved_id: format!("npcs:{slot}"),
                    patches: vec![BytePatch {
                        offset,
                        bytes: vec![0, 0, 0, 0],
                    }],
                    diagnostics: Vec::new(),
                })
            }
            AuthoringMutation::Upsert { .. } => Err(AdapterError::CodecError(
                "upsert must be resolved by runtime".into(),
            )),
        }
    }

    fn stage_asset(
        &self,
        _rom: &[u8],
        schema_id: &str,
        _id: Option<&EntityId>,
        _spec: &AssetSpec,
        _base: Option<BaseProvenance<'_>>,
    ) -> Result<StagedAuthoring, AdapterError> {
        if schema_id != "sprites" {
            return Err(AdapterError::UnknownSchema(schema_id.into()));
        }
        Ok(StagedAuthoring {
            resolved_id: "sprites:7".into(),
            patches: vec![BytePatch {
                offset: ASSET_OFFSET,
                bytes: vec![0xA1, 0xA2, 0xA3, 0xA4],
            }],
            diagnostics: Vec::new(),
        })
    }

    fn stage_script(
        &self,
        _rom: &[u8],
        schema_id: &str,
        _id: Option<&EntityId>,
        program: &ScriptProgram,
        _base: Option<BaseProvenance<'_>>,
    ) -> Result<StagedAuthoring, AdapterError> {
        if schema_id != "scripts" {
            return Err(AdapterError::UnknownSchema(schema_id.into()));
        }
        Ok(StagedAuthoring {
            resolved_id: "scripts:9".into(),
            patches: vec![BytePatch {
                offset: SCRIPT_OFFSET,
                bytes: vec![0xB1, program.blocks.len() as u8],
            }],
            diagnostics: Vec::new(),
        })
    }

    fn script_verbs(&self) -> Vec<ScriptVerbDescriptor> {
        self.verbs.clone()
    }
}

async fn setup(adapter: Arc<dyn GameAdapter>) -> (TempDir, Arc<CommandRegistry>, CommandContext) {
    let dir = TempDir::new("reconcile");
    let store = ProjectStore::open_unchecked(&dir.0).expect("open store");
    let events = EventBus::default();
    let clock = Arc::new(AtomicI64::new(1_000));
    let writer = ProjectWriter::spawn_with_clock(
        store,
        events.clone(),
        Arc::new(move || clock.load(Ordering::SeqCst)),
    )
    .expect("spawn writer");

    let mut rom = build_homebrew_rom();
    rom.resize(1024, 0);
    writer
        .create_project("p1", "Authoring Demo", &rom)
        .await
        .expect("create project");

    let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
    let catalog = AdapterCatalog::new(vec![adapter]);
    let mut reg = CommandRegistry::new();
    register_core_commands(&mut reg).expect("register core");
    register_authoring_commands(&mut reg, platform, catalog).expect("register authoring");

    let ctx = CommandContext {
        caller: CallerKind::Ui,
        active_capabilities: BTreeSet::new(),
        writer,
        events,
    };
    (dir, Arc::new(reg), ctx)
}

fn sample_bundle_resources() -> Value {
    // Deliberately put dependent NPC before sprite and script to prove topological sorting.
    json!([
        {
            "ref": "npc.scout",
            "kind": "entity",
            "op": "upsert",
            "schema_id": "npcs",
            "match_key": { "tag": { "kind": "u8", "value": 42 } },
            "fields": {
                "x": { "kind": "u8", "value": 12 },
                "sprite": { "$ref": "sprite.scout" },
                "script": { "$ref": "script.scout_intro" }
            }
        },
        {
            "ref": "script.scout_intro",
            "kind": "script",
            "schema_id": "scripts",
            "program": {
                "entry": "main",
                "blocks": [
                    {
                        "label": "main",
                        "ops": [
                            { "op": "lock_player" },
                            { "op": "verb", "name": "play_chime", "args": [{ "kind": "int", "value": 3 }] },
                            { "op": "end" }
                        ]
                    }
                ]
            }
        },
        {
            "ref": "sprite.scout",
            "kind": "asset",
            "schema_id": "sprites",
            "spec": {
                "input": { "format": "png_base64", "data": "AAAA" },
                "palette_mode": { "mode": "quantize" }
            }
        }
    ])
}

#[test]
fn plan_bundle_rejects_empty_oversized_duplicate_dangling_and_cycle_with_diagnostics() {
    // Empty bundle
    let empty = AuthoringBundle {
        expected_revision: 0,
        mode: ReconcileMode::DryRun,
        resources: Vec::new(),
    };
    let err = plan_bundle(&empty).expect_err("empty bundle must fail");
    assert_eq!(err.code(), "INVALID_PARAMS");
    assert!(err
        .to_payload()
        .diagnostics
        .iter()
        .any(|d| d.code == "EMPTY_BUNDLE"));

    // >64 resources
    let too_many = AuthoringBundle {
        expected_revision: 0,
        mode: ReconcileMode::DryRun,
        resources: (0..=MAX_AUTHORING_RESOURCES)
            .map(|i| AuthoringResource::Entity {
                resource_ref: format!("r{i}"),
                op: EntityOp::Create,
                schema_id: "npcs".into(),
                id: None,
                match_key: BTreeMap::new(),
                fields: BTreeMap::new(),
            })
            .collect(),
    };
    let err = plan_bundle(&too_many).expect_err(">64 resources must fail");
    assert_eq!(err.code(), "INVALID_PARAMS");
    assert!(err
        .to_payload()
        .diagnostics
        .iter()
        .any(|d| d.code == "BUNDLE_TOO_LARGE"));

    // Duplicate ref + dangling ref aggregated in one pass
    let dup_and_dangling: AuthoringBundle = serde_json::from_value(json!({
        "expected_revision": 0,
        "mode": "dry_run",
        "resources": [
            { "ref": "a", "kind": "entity", "op": "create", "schema_id": "npcs", "fields": {} },
            {
                "ref": "a",
                "kind": "entity",
                "op": "create",
                "schema_id": "npcs",
                "fields": { "sprite": { "$ref": "missing.sprite" } }
            }
        ]
    }))
    .expect("parse bundle");
    let err = plan_bundle(&dup_and_dangling).expect_err("dup + dangling must fail");
    assert_eq!(err.code(), "INVALID_PARAMS");
    let codes: BTreeSet<String> = err
        .to_payload()
        .diagnostics
        .into_iter()
        .map(|d| d.code)
        .collect();
    assert!(codes.contains("DUPLICATE_RESOURCE_REF"), "codes: {codes:?}");
    assert!(codes.contains("DANGLING_REF"), "codes: {codes:?}");

    // Cycle: a -> b -> a
    let cycle: AuthoringBundle = serde_json::from_value(json!({
        "expected_revision": 0,
        "mode": "dry_run",
        "resources": [
            {
                "ref": "a",
                "kind": "entity",
                "op": "create",
                "schema_id": "npcs",
                "fields": { "sprite": { "$ref": "b" } }
            },
            {
                "ref": "b",
                "kind": "entity",
                "op": "create",
                "schema_id": "npcs",
                "fields": { "sprite": { "$ref": "a" } }
            }
        ]
    }))
    .expect("parse cycle bundle");
    let err = plan_bundle(&cycle).expect_err("cycle must fail");
    assert_eq!(err.code(), "INVALID_PARAMS");
    assert!(err
        .to_payload()
        .diagnostics
        .iter()
        .any(|d| d.code == "REF_CYCLE"));
}

#[tokio::test]
async fn dry_run_resolves_topologically_with_zero_mutations_or_events() {
    let (_dir, reg, ctx) = setup(Arc::new(MockAuthoringAdapter::new())).await;
    let mut rx = ctx.events.subscribe();

    let res = reg
        .dispatch(
            "authoring_reconcile",
            json!({
                "project_id": "p1",
                "expected_revision": 0,
                "mode": "dry_run",
                "resources": sample_bundle_resources()
            }),
            &ctx,
        )
        .await
        .expect("dry_run succeeds");
    let out: AuthoringReconcileResponse = serde_json::from_value(res).expect("decode response");
    assert!(out.ok);
    assert_eq!(out.mode, ReconcileMode::DryRun);
    assert!(out.proposal.is_none());
    assert!(out.diagnostics.is_empty());

    // sprite.scout and script.scout_intro must precede npc.scout
    let pos_npc = out
        .resolved_order
        .iter()
        .position(|r| r == "npc.scout")
        .expect("npc.scout present");
    let pos_sprite = out
        .resolved_order
        .iter()
        .position(|r| r == "sprite.scout")
        .expect("sprite.scout present");
    let pos_script = out
        .resolved_order
        .iter()
        .position(|r| r == "script.scout_intro")
        .expect("script.scout_intro present");
    assert!(pos_sprite < pos_npc && pos_script < pos_npc);
    assert_eq!(
        out.resolved_refs.get("sprite.scout").map(String::as_str),
        Some("sprites:7")
    );
    assert_eq!(
        out.resolved_refs
            .get("script.scout_intro")
            .map(String::as_str),
        Some("scripts:9")
    );
    assert_eq!(
        out.resolved_refs.get("npc.scout").map(String::as_str),
        Some("npcs:0")
    );

    // Zero SQLite proposals or events emitted
    let proposals = ctx
        .writer
        .list_proposals("p1")
        .await
        .expect("list proposals");
    assert!(proposals.is_empty(), "dry_run must not write proposals");
    assert!(rx.try_recv().is_err(), "dry_run must not emit events");
}

#[tokio::test]
async fn propose_stages_one_atomic_proposal_supports_idempotent_upsert_and_checks_revision() {
    let (_dir, reg, ctx) = setup(Arc::new(MockAuthoringAdapter::new())).await;

    // Propose creates one atomic proposal
    let res = reg
        .dispatch(
            "authoring_reconcile",
            json!({
                "project_id": "p1",
                "request_id": "req-create-1",
                "expected_revision": 0,
                "mode": "propose",
                "resources": sample_bundle_resources()
            }),
            &ctx,
        )
        .await
        .expect("propose succeeds");
    let out: AuthoringReconcileResponse = serde_json::from_value(res).expect("decode response");
    assert!(out.ok);
    let proposal = out.proposal.expect("proposal staged");
    assert_eq!(
        out.planned_operations
            .iter()
            .find(|p| p.resource_ref == "npc.scout")
            .map(|p| p.resolved_op.as_str()),
        Some("create")
    );

    // Commit via UI to advance to rev 1
    let rev = ctx
        .writer
        .commit_proposal("p1", &proposal.id)
        .await
        .expect("commit proposal");
    assert_eq!(rev.rev, 1);

    // Stale expected_revision = 0 fails with REVISION_CONFLICT
    let err = reg
        .dispatch(
            "authoring_reconcile",
            json!({
                "project_id": "p1",
                "request_id": "req-stale",
                "expected_revision": 0,
                "mode": "propose",
                "resources": sample_bundle_resources()
            }),
            &ctx,
        )
        .await
        .expect_err("stale revision must fail");
    assert_eq!(err.code(), "REVISION_CONFLICT");

    // Re-running upsert on rev 1 matches tag=42 and resolves to Update instead of Create
    let res2 = reg
        .dispatch(
            "authoring_reconcile",
            json!({
                "project_id": "p1",
                "request_id": "req-update-1",
                "expected_revision": 1,
                "mode": "dry_run",
                "resources": sample_bundle_resources()
            }),
            &ctx,
        )
        .await
        .expect("upsert dry_run on rev 1 succeeds");
    let out2: AuthoringReconcileResponse = serde_json::from_value(res2).expect("decode");
    assert_eq!(
        out2.planned_operations
            .iter()
            .find(|p| p.resource_ref == "npc.scout")
            .map(|p| p.resolved_op.as_str()),
        Some("update")
    );
}

#[tokio::test]
async fn validation_and_overlap_failures_return_structured_diagnostics_without_staging_partial_proposal(
) {
    // 1. Multiple independent validation errors aggregated in one pass (bad script verb + out-of-range entity x)
    let (_dir, reg, ctx) = setup(Arc::new(MockAuthoringAdapter::new())).await;
    let err = reg
        .dispatch(
            "authoring_reconcile",
            json!({
                "project_id": "p1",
                "request_id": "req-bad-1",
                "expected_revision": 0,
                "mode": "propose",
                "resources": [
                    {
                        "ref": "script.bad",
                        "kind": "script",
                        "schema_id": "scripts",
                        "program": {
                            "entry": "main",
                            "blocks": [{
                                "label": "main",
                                "ops": [{ "op": "verb", "name": "set_weather", "args": [] }]
                            }]
                        }
                    },
                    {
                        "ref": "npc.bad",
                        "kind": "entity",
                        "op": "create",
                        "schema_id": "npcs",
                        "fields": { "tag": { "kind": "u8", "value": 5 }, "x": { "kind": "u8", "value": 99 } }
                    }
                ]
            }),
            &ctx,
        )
        .await
        .expect_err("propose with validation errors must fail");
    assert_eq!(err.code(), "INVALID_PARAMS");
    let diags = err.to_payload().diagnostics;
    assert!(diags
        .iter()
        .any(|d| d.code == "UNAVAILABLE_SCRIPT_VERB"
            && d.resource_ref.as_deref() == Some("script.bad")));
    assert!(diags.iter().any(|d| d.code == "FIELD_OUT_OF_RANGE"
        && d.resource_ref.as_deref() == Some("npc.bad")
        && d.suggested_fix.is_some()));
    assert!(
        ctx.writer
            .list_proposals("p1")
            .await
            .expect("list")
            .is_empty(),
        "must not stage partial proposal on failure"
    );

    // 2. Overlapping patches rejected without staging
    let (_dir2, reg2, ctx2) = setup(Arc::new(MockAuthoringAdapter::overlapping())).await;
    let err = reg2
        .dispatch(
            "authoring_reconcile",
            json!({
                "project_id": "p1",
                "request_id": "req-overlap",
                "expected_revision": 0,
                "mode": "propose",
                "resources": sample_bundle_resources()
            }),
            &ctx2,
        )
        .await
        .expect_err("overlapping patches must fail");
    assert_eq!(err.code(), "INVALID_PARAMS");
    assert!(err
        .to_payload()
        .diagnostics
        .iter()
        .any(|d| d.code == "PATCH_OVERLAP"));
    assert!(ctx2
        .writer
        .list_proposals("p1")
        .await
        .expect("list")
        .is_empty());
}

#[tokio::test]
async fn authoring_capabilities_script_verbs_and_mcp_gate_work_end_to_end() {
    let (_dir, reg, ctx) = setup(Arc::new(MockAuthoringAdapter::new())).await;
    let gw = McpGateway::new(
        Arc::clone(&reg),
        ctx.writer.clone(),
        ctx.events.clone(),
        Arc::new(RwLock::new(BTreeSet::new())),
        Duration::from_secs(5),
    );

    // tools/list advertises all three authoring tools and never advertises changes_commit
    let tools = gw.list_tools().expect("list tools");
    let names: BTreeSet<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    assert!(names.contains("authoring_reconcile"));
    assert!(names.contains("authoring_capabilities"));
    assert!(names.contains("script_verbs"));
    assert!(!names.contains("changes_commit"));

    // authoring_capabilities over MCP
    let cap_resp = gw
        .handle_request(
            JsonRpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(1)),
                method: "tools/call".into(),
                params: Some(json!({
                    "name": "authoring_capabilities",
                    "arguments": { "project_id": "p1" }
                })),
            },
            Caller::from("mcp-test"),
        )
        .await
        .expect("response")
        .result
        .expect("ok result");
    let cap_text = cap_resp["content"][0]["text"].as_str().expect("text");
    let caps: AuthoringCapabilitiesResponse = serde_json::from_str(cap_text).expect("decode caps");
    let npc_cap = caps
        .schemas
        .iter()
        .find(|s| s.schema_id == "npcs")
        .expect("npcs schema");
    assert!(npc_cap.operations.contains(&SchemaOperation::Create));
    assert!(npc_cap.creation_template.is_some());
    assert_eq!(npc_cap.entity_ref_targets.len(), 2);

    // script_verbs over MCP
    let verbs_resp = gw
        .handle_request(
            JsonRpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(2)),
                method: "tools/call".into(),
                params: Some(json!({
                    "name": "script_verbs",
                    "arguments": { "project_id": "p1" }
                })),
            },
            Caller::from("mcp-test"),
        )
        .await
        .expect("response")
        .result
        .expect("ok result");
    let verbs_text = verbs_resp["content"][0]["text"].as_str().expect("text");
    let verbs: ScriptVerbsResponse = serde_json::from_str(verbs_text).expect("decode verbs");
    assert_eq!(verbs.verbs.len(), 2);
    assert_eq!(verbs.verbs[0].name, "play_chime");

    // MCP can stage via authoring_reconcile mode=propose, but cannot call changes_commit
    let propose_resp = gw
        .handle_request(
            JsonRpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(3)),
                method: "tools/call".into(),
                params: Some(json!({
                    "name": "authoring_reconcile",
                    "arguments": {
                        "project_id": "p1",
                        "request_id": "mcp-req-1",
                        "expected_revision": 0,
                        "mode": "propose",
                        "resources": sample_bundle_resources()
                    }
                })),
            },
            Caller::from("mcp-test"),
        )
        .await
        .expect("response")
        .result
        .expect("ok result");
    assert_eq!(propose_resp["isError"], json!(false));
    let staged: AuthoringReconcileResponse =
        serde_json::from_str(propose_resp["content"][0]["text"].as_str().expect("text"))
            .expect("decode staged");
    let prop_id = staged.proposal.expect("proposal").id;

    let commit_resp = gw
        .handle_request(
            JsonRpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(4)),
                method: "tools/call".into(),
                params: Some(json!({
                    "name": "changes_commit",
                    "arguments": { "project_id": "p1", "proposal_id": prop_id }
                })),
            },
            Caller::from("mcp-test"),
        )
        .await
        .expect("response");
    let err = commit_resp
        .error
        .expect("changes_commit must be blocked for MCP");
    assert_eq!(
        err.data.as_ref().and_then(|d| d["code"].as_str()),
        Some("LOCAL_APPROVAL_REQUIRED")
    );
}

#[tokio::test]
async fn upsert_propagates_read_entity_failure_as_diagnostic_instead_of_creating_duplicate() {
    let (_dir, reg, ctx) = setup(Arc::new(MockAuthoringAdapter::failing_read())).await;

    let err = reg
        .dispatch(
            "authoring_reconcile",
            json!({
                "project_id": "p1",
                "request_id": "req-upsert-read-err",
                "expected_revision": 0,
                "mode": "propose",
                "resources": [
                    {
                        "ref": "npc.scout",
                        "kind": "entity",
                        "op": "upsert",
                        "schema_id": "npcs",
                        "match_key": { "tag": { "kind": "u8", "value": 42 } },
                        "fields": { "x": { "kind": "u8", "value": 12 } }
                    }
                ]
            }),
            &ctx,
        )
        .await
        .expect_err(
            "read_entity error during upsert must fail instead of falling through to Create",
        );
    assert_eq!(err.code(), "INVALID_PARAMS");
    let diags = err.to_payload().diagnostics;
    assert!(
        diags.iter().any(|d| d.code == "ADAPTER_ERROR"
            && d.resource_ref.as_deref() == Some("npc.scout")
            && d.message.contains("corrupt npc record")),
        "expected structured diagnostic for read_entity error, got {diags:?}"
    );
    assert!(
        ctx.writer
            .list_proposals("p1")
            .await
            .expect("list")
            .is_empty(),
        "must not stage a duplicate Create proposal when upsert scan fails"
    );
}

#[test]
fn a_ref_is_held_to_the_same_rules_as_other_words_on_a_suggestion() {
    let plan = |name: &str| {
        let bundle: AuthoringBundle = serde_json::from_value(json!({
            "expected_revision": 0,
            "mode": "dry_run",
            "resources": [{
                "ref": name, "kind": "entity", "op": "delete", "schema_id": "npcs", "id": "3"
            }]
        }))
        .expect("parse bundle");
        plan_bundle(&bundle)
    };
    let longest = "\u{e9}".repeat(200);
    for good in ["npc.scout", "Change Pell: Home to Tall Forge", &longest] {
        plan(good).expect("one plain line is fine");
    }
    let too_long = "x".repeat(201);
    for (bad, why) in [
        ("Delete Pell\nApproved", "one line of at most 200"),
        ("Delete Pell\u{2028}Approved", "one line of at most 200"),
        (&too_long, "one line of at most 200"),
        ("Delete \u{202e}lleP", "changes the direction of text"),
    ] {
        let err = plan(bad).expect_err("it could pass for Cartridge's own words");
        let diagnostics = err.to_payload().diagnostics;
        let [only] = diagnostics.as_slice() else {
            panic!("expected one problem, got {diagnostics:?}");
        };
        assert_eq!(only.code, "INVALID_RESOURCE_REF");
        assert_eq!(only.field_path.as_deref(), Some("/resources/0/ref"));
        assert!(only.message.contains(why), "{}", only.message);
    }
}

#[test]
fn whitespace_padded_resource_ref_is_rejected_with_structured_diagnostic() {
    let padded: AuthoringBundle = serde_json::from_value(json!({
        "expected_revision": 0,
        "mode": "dry_run",
        "resources": [
            {
                "ref": " sprite.scout ",
                "kind": "asset",
                "schema_id": "sprites",
                "spec": {
                    "input": { "format": "png_base64", "data": "AAAA" },
                    "palette_mode": { "mode": "quantize" }
                }
            },
            {
                "ref": "npc.scout",
                "kind": "entity",
                "op": "create",
                "schema_id": "npcs",
                "fields": { "sprite": { "$ref": "sprite.scout" } }
            }
        ]
    }))
    .expect("parse bundle");

    let err = plan_bundle(&padded).expect_err("whitespace-padded ref must be rejected");
    assert_eq!(err.code(), "INVALID_PARAMS");
    let diags = err.to_payload().diagnostics;
    assert!(
        diags.iter().any(|d| d.code == "INVALID_RESOURCE_REF"
            && d.field_path.as_deref() == Some("/resources/0/ref")),
        "expected INVALID_RESOURCE_REF diagnostic, got {diags:?}"
    );
}

#[path = "authoring_list_tests.rs"]
mod lists;
