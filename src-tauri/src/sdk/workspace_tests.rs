use std::collections::BTreeMap;
use std::sync::Arc;

use super::*;
use crate::sdk::{AssetInput, FieldValue};

struct NoFiles;

impl WorkspaceFiles for NoFiles {
    fn read(&self, _: &str) -> WorkspaceResult<Option<Arc<[u8]>>> {
        Ok(None)
    }

    fn list(&self, _: &str) -> WorkspaceResult<Vec<String>> {
        Ok(Vec::new())
    }

    fn exists(&self, _: &str) -> bool {
        false
    }
}

/// Only what every adapter has to say.
struct ReadsOnly;

impl SourceWorkspaceAdapter for ReadsOnly {
    fn adapter_id(&self) -> &str {
        "reads-only"
    }

    fn detect(&self, _: &dyn WorkspaceFiles) -> ProfileMatch {
        ProfileMatch::DowngradedToLayer1 {
            reason: "made up".into(),
        }
    }

    fn capabilities(&self, _: &dyn WorkspaceFiles) -> Vec<CapabilityDescriptor> {
        Vec::new()
    }

    fn schemas(&self, _: &dyn WorkspaceFiles) -> WorkspaceResult<Vec<EntitySchema>> {
        Ok(Vec::new())
    }

    fn list_entities(
        &self,
        _: &dyn WorkspaceFiles,
        _: &str,
    ) -> WorkspaceResult<Vec<EntitySummary>> {
        Ok(Vec::new())
    }

    fn read_entity(
        &self,
        _: &dyn WorkspaceFiles,
        schema_id: &str,
        _: &EntityId,
    ) -> WorkspaceResult<EntityRecord> {
        unsupported(CapabilityKind::EntityRead, schema_id)
    }
}

#[test]
fn an_adapter_that_adds_nothing_refuses_every_change() {
    let id = EntityId::from("one");
    let (schema_id, fields) = ("lamps".to_string(), BTreeMap::<String, FieldValue>::new());
    let create = AuthoringMutation::Create {
        schema_id: schema_id.clone(),
        id: None,
        fields: fields.clone(),
    };
    let update = AuthoringMutation::Update {
        schema_id: schema_id.clone(),
        id: id.clone(),
        changes: fields,
    };
    let delete = AuthoringMutation::Delete { schema_id, id };
    let program = ScriptProgram {
        entry: "main".into(),
        blocks: Vec::new(),
        metadata: BTreeMap::new(),
    };
    let picture = AssetSpec {
        input: AssetInput::PngBase64(String::new()),
        palette_mode: Default::default(),
        vram_safe_lz77: true,
    };
    let (adapter, files) = (&ReadsOnly, &NoFiles);
    for (answer, capability) in [
        (
            adapter.stage_file_patches(files, &create),
            CapabilityKind::EntityCreate,
        ),
        (
            adapter.stage_file_patches(files, &update),
            CapabilityKind::EntityEdit,
        ),
        (
            adapter.stage_file_patches(files, &delete),
            CapabilityKind::EntityDelete,
        ),
        (
            adapter.stage_script(files, "lamps", None, &program),
            CapabilityKind::ScriptEdit,
        ),
        (
            adapter.stage_asset(files, "lamps", None, &picture),
            CapabilityKind::AssetImport,
        ),
    ] {
        let refusal = AuthoringDiagnostic::unsupported_capability(capability, "lamps");
        assert_eq!(answer, Err(vec![refusal]), "{capability:?}");
    }
    assert_eq!(adapter.script_verbs(files), []);
    assert_eq!(adapter.suggested_build_profiles(files), []);
}
