use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use cartridge_lib::persistence::store::ProjectStore;
use cartridge_lib::runtime::events::EventBus;
use cartridge_lib::runtime::registry::{
    register_core_commands, CallerKind, CommandContext, CommandRegistry, RiskLevel,
};
use cartridge_lib::runtime::writer::ProjectWriter;
use serde_json::{json, Value};

fn src_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn non_test_rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let entries = fs::read_dir(dir).expect("read source dir");
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            out.extend(non_test_rs_files(&path));
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs")
            && path.file_name().and_then(|n| n.to_str()) != Some("tests.rs")
        {
            out.push(path);
        }
    }
    out.sort();
    out
}

fn non_test_code(src: &str) -> String {
    let prod = src.split("#[cfg(test)]").next().unwrap_or(src);
    prod.lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn sdk_is_dependency_free_and_deterministic() {
    let forbidden = [
        "tauri", "rusqlite", "libmgba", "cpal", "adapters", "HashMap", "HashSet",
    ];
    for file in non_test_rs_files(&src_dir().join("sdk")) {
        let code = non_test_code(&fs::read_to_string(&file).expect("read sdk file"));
        for token in forbidden {
            assert!(
                !code.contains(token),
                "{} must not reference '{token}' (pure SDK / determinism boundary)",
                file.display()
            );
        }
    }
}

#[test]
fn runtime_core_is_hexagonal_and_deterministic() {
    let core_forbidden = ["tauri", "libmgba", "cpal", "adapters", "HashMap", "HashSet"];
    for file in non_test_rs_files(&src_dir().join("runtime")) {
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let code = non_test_code(&fs::read_to_string(&file).expect("read runtime file"));
        let tokens: &[&str] = if name == "bridge.rs" {
            &["HashMap", "HashSet"]
        } else {
            &core_forbidden
        };
        for token in tokens {
            assert!(
                !code.contains(token),
                "{} must not reference '{token}' (hexagonal runtime / determinism boundary)",
                file.display()
            );
        }
    }
}

#[tokio::test]
async fn core_commands_enforce_schemas_unknown_fields_and_mcp_approval() {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "cartridge-guardrail-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("create temp dir");
    let dir = TempDir(path);

    let store = ProjectStore::open(&dir.0).expect("open store");
    let events = EventBus::default();
    let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
    let mut reg = CommandRegistry::new();
    register_core_commands(&mut reg).expect("register core commands");

    let ui_ctx = CommandContext {
        caller: CallerKind::Ui,
        active_capabilities: BTreeSet::new(),
        writer: writer.clone(),
        events: events.clone(),
    };
    let mcp_ctx = CommandContext {
        caller: CallerKind::McpAgent {
            client_id: "guardrail-agent".into(),
        },
        active_capabilities: BTreeSet::new(),
        writer,
        events,
    };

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

        // ADR-0005: MCP agents may never directly invoke CommitMutation commands.
        if cmd.risk == RiskLevel::CommitMutation {
            let err = reg
                .dispatch(&cmd.name, json!({}), &mcp_ctx)
                .await
                .expect_err("MCP commit mutation must be denied");
            assert_eq!(
                err.code(),
                "LOCAL_APPROVAL_REQUIRED",
                "command '{}' allowed MCP agent without local approval",
                cmd.name
            );
        }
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
