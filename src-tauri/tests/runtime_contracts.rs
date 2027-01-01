use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use cartridge_lib::adapters::gba_platform::GbaPlatformAdapter;
use cartridge_lib::adapters::gen3_engine::Gen3Adapter;
use cartridge_lib::emulator::service::EmulatorService;
use cartridge_lib::persistence::battery_saves::BatterySaveStore;
use cartridge_lib::persistence::store::ProjectStore;
use cartridge_lib::runtime::authoring::register_authoring_commands;
use cartridge_lib::runtime::emulator::register_emulator_commands;
use cartridge_lib::runtime::entities::{register_entity_commands, AdapterCatalog};
use cartridge_lib::runtime::events::EventBus;
use cartridge_lib::runtime::patch::register_patch_commands;
use cartridge_lib::runtime::project::register_project_commands_with_adapters;
use cartridge_lib::runtime::registry::{
    register_core_commands, CallerKind, CommandContext, CommandRegistry, RiskLevel, RuntimeError,
};
use cartridge_lib::runtime::writer::ProjectWriter;
use cartridge_lib::scenarios::register_scenario_commands;
use cartridge_lib::sdk::PlatformAdapter;
use serde_json::{json, Value};

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Every command, over an empty store.
fn all_commands() -> (CommandRegistry, ProjectWriter, EventBus, TempDir) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "cartridge-contract-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("create temp dir");
    let dir = TempDir(path);

    let store = ProjectStore::open_unchecked(&dir.0).expect("open store");
    let events = EventBus::default();
    let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
    let mut reg = CommandRegistry::new();
    let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
    let catalog = AdapterCatalog::new(vec![Arc::new(
        Gen3Adapter::builtin_emerald().expect("load builtin emerald"),
    )]);
    register_core_commands(&mut reg).expect("register core commands");
    register_project_commands_with_adapters(&mut reg, Arc::clone(&platform), catalog.clone())
        .expect("register project commands");
    register_entity_commands(&mut reg, Arc::clone(&platform), catalog.clone())
        .expect("register entity commands");
    register_authoring_commands(&mut reg, Arc::clone(&platform), catalog.clone())
        .expect("register authoring commands");
    register_patch_commands(&mut reg, platform, catalog, dir.0.join("patches"))
        .expect("register patch commands");
    let saves = BatterySaveStore::open(&dir.0).expect("open battery saves");
    let emulator = Arc::new(EmulatorService::spawn(Arc::new(saves)).expect("spawn emulator"));
    register_emulator_commands(&mut reg, emulator).expect("register emulator commands");
    register_scenario_commands(&mut reg).expect("register scenario commands");
    (reg, writer, events, dir)
}

#[tokio::test]
async fn core_commands_enforce_schemas_unknown_fields_and_mcp_approval() {
    let (reg, writer, events, _dir) = all_commands();

    let ui_ctx = CommandContext {
        caller: CallerKind::Ui,
        active_capabilities: BTreeSet::new(),
        writer: writer.clone(),
        events: events.clone(),
    };
    let mcp_ctx = CommandContext {
        caller: CallerKind::McpAgent {
            client_id: "contract-agent".into(),
        },
        active_capabilities: BTreeSet::new(),
        writer: writer.clone(),
        events: events.clone(),
    };
    let embedded_ctx = CommandContext {
        caller: CallerKind::EmbeddedAgent {
            provider: "anthropic".into(),
        },
        active_capabilities: BTreeSet::new(),
        writer,
        events,
    };

    // An agent repeats what it reads, so tools use the words the app does.
    let not_plain = [
        "blob",
        "cas",
        "commit",
        "committed",
        "entity",
        "entities",
        "field",
        "fields",
        "hunks",
        "layer",
        "lease",
        "metadata",
        "offset",
        "paginated",
        "payload",
        "pagination",
        "persisted",
        "pin",
        "proposal",
        "proposals",
        "revision",
        "revisions",
        "rewind",
        "schema",
        "schemas",
        "stage",
        "typed",
    ];
    for cmd in reg.list_commands(&BTreeSet::new()) {
        let text = cmd.description.to_lowercase();
        // Quoted words are values a tool returns, and an underscore marks a parameter or tool.
        let text: String = text.split('"').step_by(2).collect();
        let mut words = text.split(|c: char| !c.is_alphanumeric() && c != '_');
        let found = words.find(|word| not_plain.contains(word));
        assert_eq!(found, None, "{}: {}", cmd.name, cmd.description);
        assert!(cmd.description.ends_with('.'), "{}", cmd.name);
    }

    // The chat shows these words while a tool runs and after it.
    let copy = include_str!("../../src/chat/toolSummary.ts");
    let tools = reg.list_commands(&BTreeSet::new()).into_iter();
    let wordless: Vec<String> = tools
        .filter(|cmd| cmd.risk != RiskLevel::CommitMutation)
        .map(|cmd| cmd.name)
        .filter(|name| !copy.contains(&format!("\"{name}\"")))
        .collect();
    assert_eq!(wordless, Vec::<String>::new());

    // A refused value is named, with what would work.
    for (tool, args, reason) in [
        (
            "entity_search",
            json!({"project_id": "p", "schema_id": "s", "limit": 0}),
            "limit must be 1 to 100",
        ),
        (
            "entity_names",
            json!({"project_id": "p", "list": "s", "limit": 0}),
            "limit must be 1 to 200",
        ),
        (
            "project_list",
            json!({"limit": 0}),
            "limit must be 1 to 200",
        ),
        (
            "entity_search",
            json!({"project_id": " ", "schema_id": "s"}),
            "project_id can't be empty",
        ),
        (
            "rom_read_region",
            json!({"project_id": "p", "rev": -1, "offset": 0, "len": 1}),
            "rev can't be below 0",
        ),
        (
            "rom_diff",
            json!({"project_id": "p", "from_rev": -1, "to_rev": 0}),
            "from_rev can't be below 0",
        ),
        (
            "events_poll",
            json!({"after_seq": -1}),
            "after_seq can't be below 0",
        ),
        (
            "checkpoint_pin_propose",
            json!({"project_id": "p", "request_id": "r", "expected_revision": 0, "rev": -1, "label": "x"}),
            "rev can't be below 0",
        ),
        (
            "checkpoint_pin_propose",
            json!({"project_id": "p", "request_id": "r", "expected_revision": 0, "rev": 0, "label": "x".repeat(999)}),
            "label can have at most 256 characters",
        ),
        (
            "changes_commit",
            json!({}),
            "Only the person can do this, in Cartridge",
        ),
    ] {
        let err = reg.dispatch(tool, args, &mcp_ctx).await;
        assert_eq!(err.expect_err(tool).to_string(), reason, "{tool}");
    }

    let forbidden_wire_fields = ["rom_bytes", "now", "expires_at"];
    let cmds = reg.list_commands(&BTreeSet::new());
    assert!(!cmds.is_empty());

    for cmd in &cmds {
        assert_eq!(
            cmd.input_schema
                .get("additionalProperties")
                .and_then(Value::as_bool),
            Some(false),
            "command '{}' must advertise additionalProperties: false",
            cmd.name
        );
        let props = cmd
            .input_schema
            .get("properties")
            .and_then(Value::as_object)
            .expect("command properties object");
        for forbidden in forbidden_wire_fields {
            assert!(
                !props.contains_key(forbidden),
                "command '{}' must not expose untrusted wire field '{forbidden}'",
                cmd.name
            );
        }
        let reqs = cmd
            .input_schema
            .get("required")
            .and_then(Value::as_array)
            .expect("command required array");
        for req in reqs {
            let field = req.as_str().expect("required field name");
            assert!(
                props.contains_key(field),
                "command '{}' required field '{field}' missing from properties",
                cmd.name
            );
        }

        // Every command must reject unexpected fields even when all required fields are valid.
        let mut payload = sample_from_schema(&cmd.input_schema);
        payload
            .as_object_mut()
            .expect("schema object")
            .insert("__guardrail_unexpected__".into(), json!(true));
        let err = reg
            .dispatch(&cmd.name, payload, &ui_ctx)
            .await
            .expect_err("unknown field must fail closed");
        assert_eq!(
            err.code(),
            "INVALID_PARAMS",
            "command '{}' did not fail closed on unknown field",
            cmd.name
        );
        assert!(
            err.to_string().contains("__guardrail_unexpected__"),
            "command '{}' error did not reject unknown field specifically: {err}",
            cmd.name
        );

        // ADR-0005 / ADR-0007: MCP and embedded agents may never directly invoke CommitMutation.
        if cmd.risk == RiskLevel::CommitMutation {
            for (label, ctx) in [("MCP", &mcp_ctx), ("EmbeddedAgent", &embedded_ctx)] {
                let err = reg
                    .dispatch(&cmd.name, json!({}), ctx)
                    .await
                    .expect_err("agent commit mutation must be denied");
                assert_eq!(
                    err.code(),
                    "LOCAL_APPROVAL_REQUIRED",
                    "command '{}' allowed {label} without local approval",
                    cmd.name
                );
            }
        }
    }

    // Verify entity_names exposes query/offset/limit params with bounds.
    let names_cmd = cmds
        .iter()
        .find(|c| c.name == "entity_names")
        .expect("entity_names command");
    let names_props = names_cmd.input_schema["properties"]
        .as_object()
        .expect("entity_names properties");
    assert_eq!(names_props["query"]["type"], "string");
    assert_eq!(names_props["offset"]["type"], "integer");
    assert_eq!(names_props["offset"]["minimum"], 0);
    assert_eq!(names_props["limit"]["type"], "integer");
    assert_eq!(names_props["limit"]["minimum"], 1);
    assert_eq!(names_props["limit"]["maximum"], 200);

    // Verify FieldValue JSON schema covers all 15 kinds with additionalProperties: false.
    let expected_scalar_kinds = BTreeSet::from([
        "u8",
        "u16",
        "u32",
        "i8",
        "i16",
        "i32",
        "bool",
        "text",
        "pointer",
        "enum",
        "bytes",
        "entity_ref",
        "scaled_int",
        "bitset",
    ]);
    let mut expected_all_kinds = expected_scalar_kinds.clone();
    expected_all_kinds.insert("list");

    for (cmd_name, fields_ptr) in [
        ("entity_propose", "/properties/fields"),
        (
            "entity_batch_propose",
            "/properties/edits/items/properties/fields",
        ),
        (
            "change_preview",
            "/properties/edits/items/properties/fields",
        ),
    ] {
        let cmd = cmds
            .iter()
            .find(|c| c.name == cmd_name)
            .unwrap_or_else(|| panic!("missing command {cmd_name}"));
        let fields_schema = cmd
            .input_schema
            .pointer(fields_ptr)
            .unwrap_or_else(|| panic!("{cmd_name} missing {fields_ptr}"));
        let variants = fields_schema
            .pointer("/additionalProperties/anyOf")
            .and_then(Value::as_array)
            .unwrap_or_else(|| {
                panic!("{cmd_name} fields schema must list FieldValue anyOf variants")
            });

        let mut seen_kinds = BTreeSet::new();
        for variant in variants {
            assert_eq!(
                variant.get("additionalProperties").and_then(Value::as_bool),
                Some(false),
                "{cmd_name} variant must set additionalProperties: false"
            );
            let kind = variant
                .pointer("/properties/kind/enum/0")
                .and_then(Value::as_str)
                .unwrap_or_else(|| panic!("{cmd_name} variant missing kind enum"));
            seen_kinds.insert(kind);

            if kind == "scaled_int" {
                let val_schema = variant
                    .pointer("/properties/value")
                    .expect("scaled_int value schema");
                assert_eq!(val_schema["additionalProperties"], json!(false));
                assert_eq!(val_schema["minProperties"], json!(1));
                assert_eq!(val_schema["properties"]["display"]["type"], "integer");
                assert_eq!(val_schema["properties"]["raw"]["type"], "integer");
            }
            if kind == "list" {
                let item_variants = variant
                    .pointer("/properties/value/items/anyOf")
                    .and_then(Value::as_array)
                    .expect("list items anyOf");
                let item_kinds: BTreeSet<&str> = item_variants
                    .iter()
                    .filter_map(|v| v.pointer("/properties/kind/enum/0").and_then(Value::as_str))
                    .collect();
                assert_eq!(
                    item_kinds, expected_scalar_kinds,
                    "{cmd_name} list items must allow only scalar FieldValue kinds"
                );
            }
        }
        assert_eq!(
            seen_kinds, expected_all_kinds,
            "{cmd_name} must cover every FieldValue kind"
        );
    }
}

fn sample_from_schema(schema: &Value) -> Value {
    match schema.get("type").and_then(Value::as_str) {
        Some("string") => json!("sample"),
        Some("integer") => json!(schema.get("minimum").and_then(Value::as_i64).unwrap_or(0)),
        Some("boolean") => json!(false),
        Some("array") => {
            let item = schema
                .get("items")
                .map(sample_from_schema)
                .unwrap_or_else(|| json!(0));
            json!([item])
        }
        Some("object") => {
            let mut map = serde_json::Map::new();
            if let Some(props) = schema.get("properties").and_then(Value::as_object) {
                for (k, v) in props {
                    map.insert(k.clone(), sample_from_schema(v));
                }
            }
            Value::Object(map)
        }
        _ => json!(null),
    }
}

#[tokio::test]
async fn field_value_and_scaled_int_reject_unknown_keys_end_to_end() {
    use std::collections::BTreeMap;

    use cartridge_lib::homebrew_fixture::build_homebrew_rom;
    use cartridge_lib::sdk::{
        AdapterError, BytePatch, CapabilityDescriptor, CapabilityKind, EntityId, EntityRecord,
        EntitySchema, EntitySummary, FieldConstraints, FieldDescriptor, FieldDisplay, FieldType,
        FieldValue, GameAdapter, IntStorage, ProfileMatch, RomHeader, ScaledIntSpec,
        ScaledIntValue, StagedEdit,
    };

    struct StrictFieldAdapter {
        schemas: Vec<EntitySchema>,
    }

    impl StrictFieldAdapter {
        fn new() -> Self {
            Self {
                schemas: vec![EntitySchema {
                    id: "units".into(),
                    label: "Units".into(),
                    fields: vec![
                        FieldDescriptor {
                            name: "rank".into(),
                            label: "Rank".into(),
                            field_type: FieldType::U8,
                            constraints: FieldConstraints {
                                min: Some(1),
                                max: Some(99),
                                readonly: false,
                            },
                            display: FieldDisplay::default(),
                        },
                        FieldDescriptor {
                            name: "power".into(),
                            label: "Power".into(),
                            field_type: FieldType::ScaledInt(ScaledIntSpec {
                                storage: IntStorage::U8,
                                raw_max: 255,
                                display_max: 31,
                            }),
                            constraints: FieldConstraints::default(),
                            display: FieldDisplay::default(),
                        },
                    ],
                    operations: Vec::new(),
                    creation_template: None,
                    members: None,
                }],
            }
        }
    }

    impl GameAdapter for StrictFieldAdapter {
        fn match_rom(&self, _header: &RomHeader, _rom: &[u8]) -> ProfileMatch {
            ProfileMatch::Matched {
                profile_id: "strict-fields".into(),
                title: "Strict Fields".into(),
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
                ],
            }
        }

        fn schemas(&self) -> &[EntitySchema] {
            &self.schemas
        }

        fn list_entities(
            &self,
            _rom: &[u8],
            schema_id: &str,
        ) -> Result<Vec<EntitySummary>, AdapterError> {
            if schema_id == "units" {
                Ok(vec![EntitySummary {
                    id: "0".into(),
                    label: "Scout".into(),
                }])
            } else {
                Err(AdapterError::UnknownSchema(schema_id.into()))
            }
        }

        fn read_entity(
            &self,
            rom: &[u8],
            schema_id: &str,
            id: &EntityId,
        ) -> Result<EntityRecord, AdapterError> {
            if schema_id != "units" || id.as_str() != "0" {
                return Err(AdapterError::UnknownEntity {
                    schema_id: schema_id.into(),
                    id: id.clone(),
                });
            }
            Ok(EntityRecord {
                schema_id: "units".into(),
                id: "0".into(),
                fields: BTreeMap::from([
                    ("rank".into(), FieldValue::U8(rom[0xC0].clamp(1, 99))),
                    (
                        "power".into(),
                        FieldValue::ScaledInt(ScaledIntValue {
                            display: Some(0),
                            raw: Some(0),
                        }),
                    ),
                ]),
            })
        }

        fn stage_edit(
            &self,
            _rom: &[u8],
            edit: &StagedEdit,
        ) -> Result<Vec<BytePatch>, AdapterError> {
            let mut patches = Vec::new();
            if let Some(FieldValue::U8(v)) = edit.changes.get("rank") {
                patches.push(BytePatch {
                    offset: 0xC0,
                    bytes: vec![*v],
                });
            }
            if let Some(FieldValue::ScaledInt(v)) = edit.changes.get("power") {
                patches.push(BytePatch {
                    offset: 0xC1,
                    bytes: vec![v.display.unwrap_or(0) as u8],
                });
            }
            Ok(patches)
        }
    }

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "cartridge-field-unknown-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("create temp dir");
    let dir = TempDir(path);

    let store = ProjectStore::open_unchecked(&dir.0).expect("open store");
    let events = EventBus::default();
    let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
    let rom = build_homebrew_rom();
    writer
        .create_project("p1", "Strict", &rom)
        .await
        .expect("create project");

    let mut reg = CommandRegistry::new();
    let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
    let catalog = AdapterCatalog::new(vec![Arc::new(StrictFieldAdapter::new())]);
    register_entity_commands(&mut reg, platform, catalog).expect("register entities");

    let ctx = CommandContext {
        caller: CallerKind::McpAgent {
            client_id: "contract-agent".into(),
        },
        active_capabilities: BTreeSet::new(),
        writer,
        events,
    };

    for (idx, (field, bad_value)) in [
        ("rank", json!({"kind": "u8", "value": 10, "extra": true})),
        (
            "power",
            json!({"kind": "scaled_int", "value": {"display": 5}, "extra": true}),
        ),
        (
            "power",
            json!({"kind": "scaled_int", "value": {"display": 5, "extra": true}}),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let preview = reg
            .dispatch(
                "change_preview",
                json!({
                    "project_id": "p1",
                    "edits": [{"schema_id": "units", "entity_id": "0", "fields": {field: bad_value}}]
                }),
                &ctx,
            )
            .await
            .expect("change_preview responds per record");
        assert!(
            preview["records"][0]["error"].is_string(),
            "case {idx} ({field}): change_preview must refuse unknown keys"
        );
        assert_eq!(
            preview["records"][0]["after"],
            Value::Null,
            "case {idx} ({field}): refused edit must have null after"
        );

        let err = reg
            .dispatch(
                "entity_propose",
                json!({
                    "project_id": "p1",
                    "request_id": format!("req-{idx}"),
                    "expected_revision": 0,
                    "schema_id": "units",
                    "entity_id": "0",
                    "fields": {field: bad_value}
                }),
                &ctx,
            )
            .await
            .expect_err("entity_propose must reject unknown keys on FieldValue/ScaledIntValue");
        assert_eq!(err.code(), "INVALID_PARAMS", "case {idx} ({field})");
    }
}

/// The screen reads these ids as the person's own: see `stagedByPlayer` in `src/approvals/model.ts`.
#[tokio::test]
async fn agents_cannot_use_the_ids_kept_for_the_persons_own_changes() {
    let (reg, writer, events, _dir) = all_commands();
    let context = |caller| CommandContext {
        caller,
        active_capabilities: BTreeSet::new(),
        writer: writer.clone(),
        events: events.clone(),
    };
    let agents = [
        context(CallerKind::McpAgent {
            client_id: "contract-agent".into(),
        }),
        context(CallerKind::EmbeddedAgent {
            provider: "made-up".into(),
        }),
    ];
    let person = context(CallerKind::Ui);
    let is_refused = |answer: Result<Value, RuntimeError>| matches!(answer, Err(RuntimeError::InvalidParams(text)) if text.contains("kept for the person's own changes"));
    let kept = [
        "edit-1-1",
        "undo-1-1",
        " edit-1-1",
        "\n edit-9",
        "edit-1-1:kept:prop-3",
    ];
    let free = ["edit-lamp", "undo-", "req-edit-1-1", "my edit-1", "edit--1"];

    let mut tried = BTreeSet::new();
    for cmd in reg.list_commands(&BTreeSet::new()) {
        let takes_id = cmd.input_schema["properties"].get("request_id").is_some();
        if !takes_id || cmd.risk == RiskLevel::CommitMutation {
            continue;
        }
        let with = |id: &str| {
            let mut params = sample_from_schema(&cmd.input_schema);
            params["request_id"] = json!(id);
            params
        };
        for id in kept {
            for agent in &agents {
                let answer = reg.dispatch(&cmd.name, with(id), agent).await;
                assert!(
                    is_refused(answer),
                    "{} took {id:?} from {:?}",
                    cmd.name,
                    agent.caller
                );
            }
            let answer = reg.dispatch(&cmd.name, with(id), &person).await;
            assert!(
                !is_refused(answer),
                "{} refused the person's {id:?}",
                cmd.name
            );
        }
        for id in free {
            for agent in &agents {
                let answer = reg.dispatch(&cmd.name, with(id), agent).await;
                assert!(!is_refused(answer), "{} refused {id:?}", cmd.name);
            }
        }
        tried.insert(cmd.name);
    }
    for name in ["authoring_reconcile", "changes_propose", "entity_propose"] {
        assert!(tried.contains(name), "{name} wasn't tried, only {tried:?}");
    }
}

/// Versions are named by the suggestion's own id, which an agent can choose for some commands.
#[tokio::test]
async fn agents_cannot_choose_a_suggestion_id_that_stands_for_a_kept_one() {
    let (reg, writer, events, _dir) = all_commands();
    let agent = CommandContext {
        caller: CallerKind::McpAgent {
            client_id: "contract-agent".into(),
        },
        active_capabilities: BTreeSet::new(),
        writer,
        events,
    };
    let mut tried = 0;
    for cmd in reg.list_commands(&BTreeSet::new()) {
        let takes = |name| cmd.input_schema["properties"].get(name).is_some();
        if !takes("id") || !takes("request_id") || cmd.risk == RiskLevel::CommitMutation {
            continue;
        }
        let mut params = sample_from_schema(&cmd.input_schema);
        params["project_id"] = json!("p1");
        params["request_id"] = json!("r1");
        params["id"] = json!("prop-2-p1-edit-1-1");
        let answer = reg.dispatch(&cmd.name, params, &agent).await;
        assert!(
            matches!(&answer, Err(RuntimeError::InvalidParams(text)) if text.contains("kept for")),
            "{}: {answer:?}",
            cmd.name
        );
        tried += 1;
    }
    assert!(tried > 0);
}
