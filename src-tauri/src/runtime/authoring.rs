use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::persistence::store::Proposal;
use crate::runtime::authoring_merge::{was_there, Clash, Writes};
use crate::runtime::authoring_steps::{check_step_links, step_links, StepLink};
use crate::runtime::byte_suggestions::{one_line, MAX_WORDS};
use crate::runtime::entities::{read_matched_revision, validate_rev, AdapterCatalog, CatalogMatch};
use crate::runtime::registry::{
    add, parse, require_non_empty, to_json, CommandRegistry, RiskLevel, RuntimeError,
};
use crate::runtime::source_workspace::SourceWorkspaceRegistry;
use crate::runtime::staged_edits::refuse_unrecognised;
use crate::runtime::writer::{
    apply_patches, check_patches, proposal_id, ProposalDraft, ProposalPayload,
};
use crate::sdk::{
    validate_script_program, AdapterError, AssetSpec, AuthoringDiagnostic, AuthoringMutation,
    BaseProvenance, BytePatch, CapabilityDescriptor, DiagnosticSeverity, EntityId, EntitySchema,
    FieldDescriptor, FieldType, FieldValue, GameAdapter, PlatformAdapter, SchemaOperation,
    ScriptProgram, ScriptVerbDescriptor, StagedAuthoring,
};

#[path = "authoring_workspace.rs"]
mod workspace;

pub const MAX_AUTHORING_RESOURCES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReconcileMode {
    DryRun,
    Propose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityOp {
    Create,
    Update,
    Upsert,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AuthoringResource {
    Asset {
        #[serde(rename = "ref")]
        resource_ref: String,
        schema_id: String,
        #[serde(default)]
        id: Option<String>,
        spec: AssetSpec,
    },
    Script {
        #[serde(rename = "ref")]
        resource_ref: String,
        schema_id: String,
        #[serde(default)]
        id: Option<String>,
        program: Value,
    },
    Entity {
        #[serde(rename = "ref")]
        resource_ref: String,
        op: EntityOp,
        schema_id: String,
        #[serde(default)]
        id: Option<Value>,
        #[serde(default)]
        match_key: BTreeMap<String, Value>,
        #[serde(default)]
        fields: BTreeMap<String, Value>,
    },
}

impl AuthoringResource {
    fn schema_id_mut(&mut self) -> &mut String {
        match self {
            Self::Asset { schema_id, .. }
            | Self::Script { schema_id, .. }
            | Self::Entity { schema_id, .. } => schema_id,
        }
    }

    pub fn resource_ref(&self) -> &str {
        match self {
            Self::Asset { resource_ref, .. }
            | Self::Script { resource_ref, .. }
            | Self::Entity { resource_ref, .. } => resource_ref,
        }
    }

    pub fn schema_id(&self) -> &str {
        match self {
            Self::Asset { schema_id, .. }
            | Self::Script { schema_id, .. }
            | Self::Entity { schema_id, .. } => schema_id,
        }
    }

    fn kind_name(&self) -> &'static str {
        match self {
            Self::Asset { .. } => "asset",
            Self::Script { .. } => "script",
            Self::Entity { .. } => "entity",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthoringBundle {
    pub expected_revision: i64,
    pub mode: ReconcileMode,
    pub resources: Vec<AuthoringResource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthoringReconcileParams {
    project_id: String,
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    replaces: Option<String>,
    expected_revision: i64,
    mode: ReconcileMode,
    resources: Vec<AuthoringResource>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectRevParams {
    project_id: String,
    rev: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedOperation {
    pub resource_ref: String,
    pub kind: String,
    pub schema_id: String,
    pub resolved_op: String,
    pub resolved_id: String,
    pub patch_count: usize,
    pub bytes_changed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthoringReconcileResponse {
    pub project_id: String,
    pub rev: i64,
    pub mode: ReconcileMode,
    pub ok: bool,
    pub resolved_order: Vec<String>,
    pub resolved_refs: BTreeMap<String, String>,
    pub planned_operations: Vec<PlannedOperation>,
    pub patch_count: usize,
    pub bytes_changed: usize,
    pub diagnostics: Vec<AuthoringDiagnostic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<Proposal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityRefTarget {
    pub field: String,
    pub target_schema: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaAuthoringCapability {
    pub schema_id: String,
    pub label: String,
    pub operations: Vec<SchemaOperation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creation_template: Option<BTreeMap<String, FieldValue>>,
    pub entity_ref_targets: Vec<EntityRefTarget>,
    /// Only for a source folder, whose schemas no other command returns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldDescriptor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetConstraints {
    pub max_opaque_colors: u8,
    pub tile_width: u8,
    pub tile_height: u8,
    pub palette_modes: Vec<String>,
    pub input_formats: Vec<String>,
    pub vram_safe_lz77_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthoringCapabilitiesResponse {
    pub project_id: String,
    pub rev: i64,
    pub profile_id: Option<String>,
    pub capabilities: Vec<CapabilityDescriptor>,
    pub schemas: Vec<SchemaAuthoringCapability>,
    pub asset_constraints: AssetConstraints,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptVerbsResponse {
    pub project_id: String,
    pub rev: i64,
    pub profile_id: Option<String>,
    pub verbs: Vec<ScriptVerbDescriptor>,
}

fn diag_error(
    code: &str,
    resource_ref: Option<String>,
    field_path: Option<String>,
    message: impl Into<String>,
    constraints: BTreeMap<String, String>,
    suggested_fix: impl Into<String>,
) -> AuthoringDiagnostic {
    AuthoringDiagnostic {
        code: code.to_string(),
        severity: DiagnosticSeverity::Error,
        resource_ref,
        field_path,
        message: message.into(),
        constraints,
        suggested_fix: Some(suggested_fix.into()),
    }
}

fn validation_err(diagnostics: Vec<AuthoringDiagnostic>) -> RuntimeError {
    let errors = diagnostics
        .iter()
        .filter(|d| d.severity == DiagnosticSeverity::Error)
        .count();
    let message = match diagnostics.first() {
        Some(first) if errors <= 1 => first.message.clone(),
        Some(first) => format!(
            "Authoring bundle failed validation with {errors} errors (first: {})",
            first.message
        ),
        None => "Authoring bundle failed validation".to_string(),
    };
    RuntimeError::AuthoringValidation {
        message,
        diagnostics,
    }
}

fn collect_value_refs(
    val: &Value,
    path: &str,
    owner_ref: &str,
    out_refs: &mut Vec<(String, String)>,
    diagnostics: &mut Vec<AuthoringDiagnostic>,
) {
    match val {
        Value::Object(map) => {
            if let Some(target) = map.get("$ref") {
                if map.len() != 1 {
                    diagnostics.push(diag_error(
                        "INVALID_REF_SYNTAX",
                        Some(owner_ref.to_string()),
                        Some(path.to_string()),
                        "A $ref object may only contain the \"$ref\" key.",
                        BTreeMap::new(),
                        "Replace this object with {\"$ref\": \"<resource_ref>\"}.",
                    ));
                    return;
                }
                match target.as_str() {
                    Some(raw) if !raw.trim().is_empty() && raw == raw.trim() => {
                        out_refs.push((raw.to_string(), path.to_string()))
                    }
                    Some(raw) if !raw.trim().is_empty() => diagnostics.push(diag_error(
                        "INVALID_REF_SYNTAX",
                        Some(owner_ref.to_string()),
                        Some(path.to_string()),
                        format!(
                            "\"$ref\" value '{raw}' must not have leading or trailing whitespace."
                        ),
                        BTreeMap::new(),
                        format!(
                            "Use \"{}\" without leading or trailing whitespace.",
                            raw.trim()
                        ),
                    )),
                    _ => diagnostics.push(diag_error(
                        "INVALID_REF_SYNTAX",
                        Some(owner_ref.to_string()),
                        Some(path.to_string()),
                        "\"$ref\" must be a non-empty string.",
                        BTreeMap::new(),
                        "Provide the non-empty ref name of another resource in the bundle.",
                    )),
                }
                return;
            }
            for (k, v) in map {
                let child_path = format!("{path}/{k}");
                collect_value_refs(v, &child_path, owner_ref, out_refs, diagnostics);
            }
        }
        Value::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                let child_path = format!("{path}/{i}");
                collect_value_refs(v, &child_path, owner_ref, out_refs, diagnostics);
            }
        }
        _ => {}
    }
}

fn collect_resource_refs(
    res: &AuthoringResource,
    idx: usize,
    diagnostics: &mut Vec<AuthoringDiagnostic>,
) -> Vec<(String, String)> {
    let mut refs = Vec::new();
    let owner = res.resource_ref();
    match res {
        AuthoringResource::Asset { .. } => {}
        AuthoringResource::Script { program, .. } => {
            let path = format!("/resources/{idx}/program");
            collect_value_refs(program, &path, owner, &mut refs, diagnostics);
        }
        AuthoringResource::Entity {
            id,
            match_key,
            fields,
            ..
        } => {
            if let Some(id_val) = id {
                let path = format!("/resources/{idx}/id");
                collect_value_refs(id_val, &path, owner, &mut refs, diagnostics);
            }
            for (k, v) in match_key {
                let path = format!("/resources/{idx}/match_key/{k}");
                collect_value_refs(v, &path, owner, &mut refs, diagnostics);
            }
            for (k, v) in fields {
                let path = format!("/resources/{idx}/fields/{k}");
                collect_value_refs(v, &path, owner, &mut refs, diagnostics);
            }
        }
    }
    refs
}

/// Validates bundle structure, `$ref` edges, and returns a deterministic topological order.
pub fn plan_bundle(bundle: &AuthoringBundle) -> Result<Vec<usize>, RuntimeError> {
    let mut diagnostics = Vec::new();

    if bundle.expected_revision < 0 {
        diagnostics.push(diag_error(
            "INVALID_REVISION",
            None,
            Some("/expected_revision".into()),
            "expected_revision can't be below 0",
            BTreeMap::from([("min".into(), "0".into())]),
            "Pass a non-negative expected_revision from project_get or revision_list.",
        ));
    }

    if bundle.resources.is_empty() {
        diagnostics.push(diag_error(
            "EMPTY_BUNDLE",
            None,
            Some("/resources".into()),
            "Authoring bundle must contain at least one resource.",
            BTreeMap::from([("min_resources".into(), "1".into())]),
            "Add at least one asset, script, or entity resource to resources.",
        ));
    } else if bundle.resources.len() > MAX_AUTHORING_RESOURCES {
        diagnostics.push(diag_error(
            "BUNDLE_TOO_LARGE",
            None,
            Some("/resources".into()),
            format!(
                "Authoring bundle has {} resources; maximum is {MAX_AUTHORING_RESOURCES}.",
                bundle.resources.len()
            ),
            BTreeMap::from([
                ("max_resources".into(), MAX_AUTHORING_RESOURCES.to_string()),
                ("actual".into(), bundle.resources.len().to_string()),
            ]),
            format!(
                "Split the bundle into batches of at most {MAX_AUTHORING_RESOURCES} resources."
            ),
        ));
    }

    let mut ref_to_idx: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, res) in bundle.resources.iter().enumerate() {
        let raw_ref = res.resource_ref();
        let r = raw_ref.trim();
        if r.is_empty() {
            diagnostics.push(diag_error(
                "EMPTY_RESOURCE_REF",
                None,
                Some(format!("/resources/{idx}/ref")),
                format!("Resource at index {idx} has an empty ref."),
                BTreeMap::new(),
                "Assign a unique non-empty ref string to each resource.",
            ));
        } else {
            if raw_ref != r {
                diagnostics.push(diag_error(
                    "INVALID_RESOURCE_REF",
                    Some(raw_ref.to_string()),
                    Some(format!("/resources/{idx}/ref")),
                    format!(
                        "Resource ref '{raw_ref}' must not have leading or trailing whitespace."
                    ),
                    BTreeMap::new(),
                    format!("Rename ref to '{r}' without leading or trailing whitespace."),
                ));
            }
            // Shown to the person as what the suggestion changes.
            if let Err(why) = one_line(r, MAX_WORDS) {
                diagnostics.push(diag_error(
                    "INVALID_RESOURCE_REF",
                    None,
                    Some(format!("/resources/{idx}/ref")),
                    format!("ref {why}"),
                    BTreeMap::from([("max_length".into(), MAX_WORDS.to_string())]),
                    "Use a short plain name for this resource.",
                ));
            }
            if let Some(&first_idx) = ref_to_idx.get(r) {
                diagnostics.push(diag_error(
                    "DUPLICATE_RESOURCE_REF",
                    Some(r.to_string()),
                    Some(format!("/resources/{idx}/ref")),
                    format!(
                        "Duplicate resource ref '{r}' (already declared at index {first_idx})."
                    ),
                    BTreeMap::from([
                        ("first_index".into(), first_idx.to_string()),
                        ("duplicate_index".into(), idx.to_string()),
                    ]),
                    format!("Rename resource {idx} to a unique ref."),
                ));
            } else {
                ref_to_idx.insert(r, idx);
            }
        }

        if res.schema_id().trim().is_empty() {
            diagnostics.push(diag_error(
                "EMPTY_SCHEMA_ID",
                Some(r.to_string()),
                Some(format!("/resources/{idx}/schema_id")),
                "schema_id can't be empty.",
                BTreeMap::new(),
                "Set schema_id to one of the schemas returned by authoring_capabilities.",
            ));
        }

        if let AuthoringResource::Entity {
            op,
            id,
            match_key,
            fields,
            ..
        } = res
        {
            match op {
                EntityOp::Update => {
                    if id.is_none() {
                        diagnostics.push(diag_error(
                            "MISSING_ENTITY_ID",
                            Some(r.to_string()),
                            Some(format!("/resources/{idx}/id")),
                            "Entity update requires an id.",
                            BTreeMap::new(),
                            "Provide the target entity id or use op=\"upsert\" with match_key.",
                        ));
                    }
                    if fields.is_empty() {
                        diagnostics.push(diag_error(
                            "EMPTY_ENTITY_FIELDS",
                            Some(r.to_string()),
                            Some(format!("/resources/{idx}/fields")),
                            "Entity update requires at least one field change.",
                            BTreeMap::new(),
                            "Provide one or more field values to update.",
                        ));
                    }
                }
                EntityOp::Delete if id.is_none() => {
                    diagnostics.push(diag_error(
                        "MISSING_ENTITY_ID",
                        Some(r.to_string()),
                        Some(format!("/resources/{idx}/id")),
                        "Entity delete requires an id.",
                        BTreeMap::new(),
                        "Provide the target entity id to delete.",
                    ));
                }
                EntityOp::Upsert if match_key.is_empty() => {
                    diagnostics.push(diag_error(
                        "EMPTY_MATCH_KEY",
                        Some(r.to_string()),
                        Some(format!("/resources/{idx}/match_key")),
                        "Entity upsert requires a non-empty match_key.",
                        BTreeMap::new(),
                        "Provide match_key fields that uniquely identify the logical entity.",
                    ));
                }
                _ => {}
            }
        }
    }

    let n = bundle.resources.len();
    let mut in_degree = vec![0usize; n];
    let mut dependents: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    let available_refs = ref_to_idx.keys().copied().collect::<Vec<_>>().join(", ");

    for (idx, res) in bundle.resources.iter().enumerate() {
        let refs = collect_resource_refs(res, idx, &mut diagnostics);
        for (target_ref, path) in refs {
            match ref_to_idx.get(target_ref.as_str()) {
                Some(&dep_idx) => {
                    let target = bundle.resources.get(dep_idx);
                    if let Some(AuthoringResource::Entity {
                        op: EntityOp::Delete,
                        schema_id,
                        ..
                    }) = target
                    {
                        let mut deleted = deleted_in_bundle(&target_ref, schema_id, &path);
                        deleted.resource_ref = Some(res.resource_ref().to_string());
                        diagnostics.push(deleted);
                    }
                    if let Some(dep_set) = dependents.get_mut(dep_idx) {
                        if dep_set.insert(idx) {
                            if let Some(deg) = in_degree.get_mut(idx) {
                                *deg = deg.saturating_add(1);
                            }
                        }
                    }
                }
                None => {
                    diagnostics.push(diag_error(
                        "DANGLING_REF",
                        Some(res.resource_ref().to_string()),
                        Some(path),
                        format!("Reference '$ref: {target_ref}' does not match any resource in this bundle."),
                        BTreeMap::from([
                            ("target_ref".into(), target_ref),
                            ("available_refs".into(), available_refs.clone()),
                        ]),
                        "Add a resource with that ref or point $ref to an existing resource in the bundle.",
                    ));
                }
            }
        }
    }

    let mut ready: BTreeSet<usize> = in_degree
        .iter()
        .enumerate()
        .filter_map(|(i, &deg)| (deg == 0).then_some(i))
        .collect();
    let mut order = Vec::with_capacity(n);

    while let Some(idx) = ready.pop_first() {
        order.push(idx);
        if let Some(deps) = dependents.get(idx) {
            for &dependent in deps {
                if let Some(deg) = in_degree.get_mut(dependent) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.insert(dependent);
                    }
                }
            }
        }
    }

    if order.len() < n {
        let cycle_refs: Vec<&str> = in_degree
            .iter()
            .enumerate()
            .filter_map(|(i, &deg)| {
                (deg > 0)
                    .then(|| bundle.resources.get(i).map(AuthoringResource::resource_ref))
                    .flatten()
            })
            .collect();
        let cycle_list = cycle_refs.join(", ");
        for (idx, &deg) in in_degree.iter().enumerate() {
            if deg > 0 {
                let r = bundle
                    .resources
                    .get(idx)
                    .map(|res| res.resource_ref().to_string());
                diagnostics.push(diag_error(
                    "REF_CYCLE",
                    r,
                    Some(format!("/resources/{idx}")),
                    format!("Circular $ref dependency detected involving: {cycle_list}."),
                    BTreeMap::from([("cycle_refs".into(), cycle_list.clone())]),
                    "Break the circular $ref dependency so resources form an acyclic graph.",
                ));
            }
        }
    }

    if !diagnostics.is_empty() {
        return Err(validation_err(diagnostics));
    }

    Ok(order)
}

fn resolve_refs_in_value(
    val: &Value,
    resolved: &BTreeMap<String, String>,
    wrap_entity_ref: bool,
) -> Value {
    match val {
        Value::Object(map) => {
            if map.len() == 1 {
                if let Some(target_ref) = map.get("$ref").and_then(Value::as_str) {
                    if let Some(target_id) = resolved.get(target_ref) {
                        return if wrap_entity_ref {
                            json!({"kind": "entity_ref", "value": target_id})
                        } else {
                            Value::String(target_id.clone())
                        };
                    }
                }
            }
            if map.contains_key("kind") && map.contains_key("value") {
                let is_list = map.get("kind").and_then(Value::as_str) == Some("list");
                let mut out = serde_json::Map::with_capacity(map.len());
                for (k, v) in map {
                    let resolved_v = if k == "value" {
                        if is_list {
                            match v {
                                Value::Array(items) => Value::Array(
                                    items
                                        .iter()
                                        .map(|item| resolve_refs_in_value(item, resolved, true))
                                        .collect(),
                                ),
                                other => resolve_refs_in_value(other, resolved, false),
                            }
                        } else {
                            resolve_refs_in_value(v, resolved, false)
                        }
                    } else {
                        v.clone()
                    };
                    out.insert(k.clone(), resolved_v);
                }
                return Value::Object(out);
            }
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k.clone(), resolve_refs_in_value(v, resolved, false));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| resolve_refs_in_value(item, resolved, false))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn parse_field_map(
    raw: &BTreeMap<String, Value>,
    resolved: &BTreeMap<String, String>,
    resource_ref: &str,
    path_prefix: &str,
    diagnostics: &mut Vec<AuthoringDiagnostic>,
) -> BTreeMap<String, FieldValue> {
    let mut out = BTreeMap::new();
    for (k, v) in raw {
        let resolved_val = resolve_refs_in_value(v, resolved, true);
        match serde_json::from_value::<FieldValue>(resolved_val) {
            Ok(fv) => {
                out.insert(k.clone(), fv);
            }
            Err(e) => {
                diagnostics.push(diag_error(
                    "INVALID_FIELD_VALUE",
                    Some(resource_ref.to_string()),
                    Some(format!("{path_prefix}/{k}")),
                    format!("Invalid value for '{k}': {e}"),
                    BTreeMap::new(),
                    "Pass a tagged FieldValue such as {\"kind\":\"u8\",\"value\":10} or {\"$ref\":\"<ref>\"}.",
                ));
            }
        }
    }
    out
}

fn parse_entity_id(
    raw: &Option<Value>,
    resolved: &BTreeMap<String, String>,
    resource_ref: &str,
    idx: usize,
    diagnostics: &mut Vec<AuthoringDiagnostic>,
) -> Option<EntityId> {
    let val = raw.as_ref()?;
    let resolved_val = resolve_refs_in_value(val, resolved, false);
    match resolved_val
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(s) => Some(EntityId(s.to_string())),
        None => {
            diagnostics.push(diag_error(
                "INVALID_ENTITY_ID",
                Some(resource_ref.to_string()),
                Some(format!("/resources/{idx}/id")),
                "Entity id must resolve to a non-empty string.",
                BTreeMap::new(),
                "Provide a string entity id or a $ref to a resource.",
            ));
            None
        }
    }
}

fn deleted_in_bundle(id: &str, schema_id: &str, path: &str) -> AuthoringDiagnostic {
    diag_error(
        "ENTITY_DELETED_IN_BUNDLE",
        None,
        Some(path.into()),
        format!("An earlier resource in this bundle deletes '{id}' in '{schema_id}'."),
        BTreeMap::from([("id".into(), id.into())]),
        "Remove one of the two. Ids and keys mean the records as they were before the bundle.",
    )
}

/// A link is written as one id, whether it came as text or as a link.
fn read_links_in_key(
    schemas: &[EntitySchema],
    schema_id: &str,
    match_key: &mut BTreeMap<String, FieldValue>,
) {
    let schema = schemas.iter().find(|schema| schema.id == schema_id);
    for field in schema.map_or(&[][..], |schema| &schema.fields) {
        if let (FieldType::EntityRef { .. }, Some(value)) =
            (&field.field_type, match_key.get_mut(&field.name))
        {
            if let FieldValue::Text(id) = value {
                *value = FieldValue::EntityRef(std::mem::take(id));
            }
        }
    }
}

/// The first record that holds every value of `match_key`, where `id` is its own id.
fn find_match(
    adapter: &dyn GameAdapter,
    rom: &[u8],
    schema_id: &str,
    match_key: &BTreeMap<String, FieldValue>,
) -> Result<Option<EntityId>, AdapterError> {
    for summary in adapter.list_entities(rom, schema_id)? {
        let record = adapter.read_entity(rom, schema_id, &summary.id)?;
        let matched = match_key.iter().all(|(k, expected)| {
            if let Some(actual) = record.fields.get(k) {
                actual == expected
            } else if k == "id" {
                matches!(
                    expected,
                    FieldValue::Text(s) | FieldValue::EntityRef(s) if s == record.id.as_str()
                )
            } else {
                false
            }
        });
        if matched {
            return Ok(Some(record.id));
        }
    }
    Ok(None)
}

/// `found` is the record an upsert's key means, or `None` to make a new one from the key.
fn resolve_upsert_mutation(
    schema_id: &str,
    found: Option<EntityId>,
    match_key: BTreeMap<String, FieldValue>,
    mut fields: BTreeMap<String, FieldValue>,
) -> (&'static str, AuthoringMutation) {
    let schema_id = schema_id.to_string();
    if let Some(id) = found {
        let changes = fields;
        return (
            "update",
            AuthoringMutation::Update {
                schema_id,
                id,
                changes,
            },
        );
    }
    for (name, value) in match_key {
        fields.entry(name).or_insert(value);
    }
    let id = None;
    (
        "create",
        AuthoringMutation::Create {
            schema_id,
            id,
            fields,
        },
    )
}

fn adapter_err_to_diagnostic(err: AdapterError, resource_ref: &str) -> AuthoringDiagnostic {
    match err {
        AdapterError::UnsupportedCapability { mut diagnostic, .. } => {
            diagnostic.resource_ref = Some(resource_ref.to_string());
            *diagnostic
        }
        AdapterError::UnknownSchema(schema_id) => diag_error(
            "UNKNOWN_SCHEMA",
            Some(resource_ref.to_string()),
            Some("/schema_id".into()),
            format!("Unknown schema '{schema_id}'."),
            BTreeMap::from([("schema_id".into(), schema_id)]),
            "Call authoring_capabilities to list valid schema_id values.",
        ),
        AdapterError::UnknownEntity { schema_id, id } => diag_error(
            "ENTITY_REF_MISSING",
            Some(resource_ref.to_string()),
            Some("/id".into()),
            format!("Entity '{id}' not found in '{schema_id}'."),
            BTreeMap::from([("schema_id".into(), schema_id), ("id".into(), id.0)]),
            "Use entity_search to find an existing id, or use op=\"upsert\" to create if absent.",
        ),
        AdapterError::UnknownField { schema_id, field } => diag_error(
            "UNKNOWN_FIELD",
            Some(resource_ref.to_string()),
            Some(format!("/fields/{field}")),
            format!("Schema '{schema_id}' has no field '{field}'."),
            BTreeMap::from([("schema_id".into(), schema_id), ("field".into(), field)]),
            "Remove this field or check entity_schemas for valid field names.",
        ),
        AdapterError::TypeMismatch { field, expected } => diag_error(
            "TYPE_MISMATCH",
            Some(resource_ref.to_string()),
            Some(format!("/fields/{field}")),
            format!("Field '{field}' expects {expected}."),
            BTreeMap::from([
                ("field".into(), field),
                ("expected".into(), expected.to_string()),
            ]),
            format!("Provide a {expected} value for this field."),
        ),
        AdapterError::ConstraintViolation { field, message } => diag_error(
            "CONSTRAINT_VIOLATION",
            Some(resource_ref.to_string()),
            Some(format!("/fields/{field}")),
            message,
            BTreeMap::from([("field".into(), field)]),
            "Adjust the field value to satisfy the schema constraints.",
        ),
        other => diag_error(
            "ADAPTER_ERROR",
            Some(resource_ref.to_string()),
            None,
            other.to_string(),
            BTreeMap::new(),
            "Inspect the diagnostic message and adjust the resource before retrying.",
        ),
    }
}

fn asset_constraints() -> AssetConstraints {
    AssetConstraints {
        max_opaque_colors: 15,
        tile_width: 8,
        tile_height: 8,
        palette_modes: vec![
            "indexed_exact".into(),
            "preserve_palette".into(),
            "quantize".into(),
        ],
        input_formats: vec!["rgba".into(), "png_base64".into()],
        vram_safe_lz77_default: true,
    }
}

fn collect_entity_ref_targets(schema: &EntitySchema) -> Vec<EntityRefTarget> {
    let mut targets = Vec::new();
    for field in &schema.fields {
        match &field.field_type {
            FieldType::EntityRef { target_schema } => targets.push(EntityRefTarget {
                field: field.name.clone(),
                target_schema: target_schema.clone(),
            }),
            FieldType::List(spec) => {
                if let FieldType::EntityRef { target_schema } = spec.item_type.as_ref() {
                    targets.push(EntityRefTarget {
                        field: field.name.clone(),
                        target_schema: target_schema.clone(),
                    });
                }
            }
            _ => {}
        }
    }
    targets
}

fn is_ref(given: &Value) -> bool {
    given.get("$ref").is_some()
}

impl From<EntitySchema> for SchemaAuthoringCapability {
    fn from(s: EntitySchema) -> Self {
        let entity_ref_targets = collect_entity_ref_targets(&s);
        Self {
            schema_id: s.id,
            label: s.label,
            operations: s.operations,
            creation_template: s.creation_template,
            entity_ref_targets,
            fields: Vec::new(),
        }
    }
}

/// Refuses a `$ref` to anything but a record of this kind, as an id only means one within a kind.
pub(super) fn check_ref_kind(
    planned: &[PlannedOperation],
    target: &str,
    schema_id: &str,
    path: &str,
) -> Result<(), Box<AuthoringDiagnostic>> {
    let mut planned = planned.iter();
    let planned = planned.find(|planned| planned.resource_ref == target);
    match planned.filter(|planned| planned.schema_id != schema_id) {
        None => Ok(()),
        Some(PlannedOperation {
            resource_ref,
            schema_id: other,
            ..
        }) => Err(Box::new(diag_error(
            "REF_WRONG_KIND",
            None,
            Some(path.into()),
            format!("'{resource_ref}' is in '{other}', not '{schema_id}'."),
            BTreeMap::from([("target_ref".into(), resource_ref.clone())]),
            format!("Use the $ref of a resource whose schema_id is '{schema_id}'."),
        ))),
    }
}

/// Every `$ref` in `given`, however deep, has to be to a record of this kind.
fn check_refs_in(
    planned: &[PlannedOperation],
    given: &Value,
    schema_id: &str,
    path: &str,
) -> Result<(), Box<AuthoringDiagnostic>> {
    // Badly written ones were refused when the bundle was planned.
    let (mut refs, mut told) = (Vec::new(), Vec::new());
    collect_value_refs(given, path, "", &mut refs, &mut told);
    refs.iter()
        .try_for_each(|(target, at)| check_ref_kind(planned, target, schema_id, at))
}

fn check_ref_kinds(
    planned: &[PlannedOperation],
    (id, key_id): (Option<&Value>, Option<&Value>),
    schema_id: &str,
) -> Result<(), Box<AuthoringDiagnostic>> {
    for (given, path) in [(id, "/id"), (key_id, "/match_key/id")] {
        if let Some(given) = given {
            check_refs_in(planned, given, schema_id, path)?;
        }
    }
    Ok(())
}

/// Values that link to records of another kind than the field does.
fn check_field_refs(
    planned: &[PlannedOperation],
    adapter: &dyn GameAdapter,
    schema_id: &str,
    (values, path): (&BTreeMap<String, Value>, &str),
) -> Result<(), Box<AuthoringDiagnostic>> {
    let schema = adapter.schemas().iter().find(|s| s.id == schema_id);
    for field in schema.map_or(&[][..], |schema| &schema.fields) {
        let mut link = &field.field_type;
        while let FieldType::List(spec) = link {
            link = &spec.item_type;
        }
        if let (FieldType::EntityRef { target_schema }, Some(given)) =
            (link, values.get(&field.name))
        {
            let target = adapter.canonical_schema_id(target_schema);
            check_refs_in(planned, given, target, &format!("{path}/{}", field.name))?;
        }
    }
    Ok(())
}

fn key_fits_only_this_bundle() -> AuthoringDiagnostic {
    diag_error(
        "KEY_FITS_ONLY_THIS_BUNDLE",
        None,
        Some("/match_key".into()),
        "Only something an earlier part of this bundle adds or changes fits this key.",
        BTreeMap::new(),
        "Use its $ref as the id of an update. A key means the records as they were before the bundle.",
    )
}

struct ReconcileState {
    working_rom: Vec<u8>,
    writes: Writes,
    resolved_refs: BTreeMap<String, String>,
    planned_operations: Vec<PlannedOperation>,
    diagnostics: Vec<AuthoringDiagnostic>,
    failed_refs: BTreeSet<String>,
}

impl ReconcileState {
    fn new(rom: Vec<u8>) -> Self {
        Self {
            working_rom: rom,
            writes: Writes::default(),
            resolved_refs: BTreeMap::new(),
            planned_operations: Vec::new(),
            diagnostics: Vec::new(),
            failed_refs: BTreeSet::new(),
        }
    }

    fn apply_staged(
        &mut self,
        res: &AuthoringResource,
        resolved_op: &str,
        staged: StagedAuthoring,
        adapter: &dyn GameAdapter,
        mutation: Option<&AuthoringMutation>,
    ) {
        let resource_ref = res.resource_ref().to_string();
        let mut has_error = false;
        for mut diag in staged.diagnostics {
            if diag.resource_ref.is_none() {
                diag.resource_ref = Some(resource_ref.clone());
            }
            if diag.severity == DiagnosticSeverity::Error {
                has_error = true;
            }
            self.diagnostics.push(diag);
        }
        if has_error {
            self.failed_refs.insert(resource_ref);
            return;
        }

        if let Err(err) = check_patches(self.working_rom.len(), &staged.patches) {
            self.diagnostics.push(diag_error(
                "PATCH_OUT_OF_BOUNDS",
                Some(resource_ref.clone()),
                None,
                err.to_string(),
                BTreeMap::new(),
                "Ensure the staged bytes fit within the ROM bounds.",
            ));
            self.failed_refs.insert(resource_ref);
            return;
        }

        let before: Vec<BytePatch> = staged
            .patches
            .iter()
            .filter_map(|patch| {
                let end = patch.offset.checked_add(patch.bytes.len())?;
                Some(BytePatch {
                    offset: patch.offset,
                    bytes: self.working_rom.get(patch.offset..end)?.to_vec(),
                })
            })
            .collect();
        // A change to what is already there writes nothing.
        if !staged.patches.is_empty() {
            if let Err(err) = apply_patches(&mut self.working_rom, &staged.patches) {
                self.diagnostics.push(diag_error(
                    "PATCH_APPLY_FAILED",
                    Some(resource_ref.clone()),
                    None,
                    err.to_string(),
                    BTreeMap::new(),
                    "Check patch bounds and retry.",
                ));
                self.failed_refs.insert(resource_ref);
                return;
            }
        }
        let checked = self
            .writes
            .check(adapter, &self.working_rom, &staged.patches, mutation);
        if let Err(clash) = checked {
            for patch in before.iter().rev() {
                // These bytes were just read from the same places.
                let _ = apply_patches(&mut self.working_rom, std::slice::from_ref(patch));
            }
            self.diagnostics.push(match clash {
                Clash::SameBytes => diag_error(
                    "PATCH_OVERLAP",
                    Some(resource_ref.clone()),
                    None,
                    format!(
                        "Resource '{resource_ref}' writes bytes that overlap an earlier resource in this bundle."
                    ),
                    BTreeMap::new(),
                    "Remove duplicate or conflicting writes so each resource targets disjoint ROM bytes.",
                ),
                Clash::Undoes(earlier) => diag_error(
                    "CONFLICTING_CHANGE",
                    Some(resource_ref.clone()),
                    None,
                    format!("Resource '{resource_ref}' would undo what '{earlier}' changes."),
                    BTreeMap::from([("conflicts_with".into(), earlier)]),
                    "Set each value of a record only once in a bundle, and don't change a record it also deletes.",
                ),
            });
            self.failed_refs.insert(resource_ref);
            return;
        }

        let bytes_changed = staged
            .patches
            .iter()
            .fold(0usize, |acc, p| acc.saturating_add(p.bytes.len()));
        let patch_count = staged.patches.len();
        self.writes.add(
            adapter,
            &self.working_rom,
            &resource_ref,
            staged.patches,
            mutation,
            &staged.resolved_id,
        );
        if let Some(AuthoringMutation::Delete { schema_id, id }) = mutation {
            self.follow_delete(adapter, (schema_id, id));
        }
        self.resolved_refs
            .insert(resource_ref.clone(), staged.resolved_id.clone());
        self.planned_operations.push(PlannedOperation {
            resource_ref,
            kind: res.kind_name().to_string(),
            schema_id: res.schema_id().to_string(),
            resolved_op: resolved_op.to_string(),
            resolved_id: staged.resolved_id,
            patch_count,
            bytes_changed,
        });
    }

    /// Ids of records the bundle made or changed are reported as they are at the end.
    fn follow_delete(&mut self, adapter: &dyn GameAdapter, deleted: (&str, &EntityId)) {
        for planned in &mut self.planned_operations {
            let id = EntityId::from(planned.resolved_id.as_str());
            let is_record = planned.kind == "entity" && planned.resolved_op != "delete";
            let moved = adapter.id_after_delete(deleted, (&planned.schema_id, &id));
            if let Some(moved) = moved.filter(|_| is_record) {
                planned.resolved_id.clone_from(&moved.0);
                self.resolved_refs
                    .insert(planned.resource_ref.clone(), moved.0);
            }
        }
    }

    /// Where the record `id` meant before the bundle is now. A `$ref` is already up to date.
    fn find_given(
        &self,
        (adapter, before): (&dyn GameAdapter, &[u8]),
        schema_id: &str,
        id: EntityId,
        is_ref: bool,
    ) -> Result<EntityId, Box<AuthoringDiagnostic>> {
        if is_ref {
            return Ok(id);
        }
        was_there(adapter, before, schema_id, &id)
            .map_err(|err| Box::new(adapter_err_to_diagnostic(err, "")))?;
        self.writes
            .current_id(adapter, schema_id, &id)
            .ok_or_else(|| Box::new(deleted_in_bundle(id.as_str(), schema_id, "/id")))
    }

    /// `program` with the id that each record its steps link to has now.
    fn resolve_steps(
        &self,
        (adapter, before): (&dyn GameAdapter, &[u8]),
        program: &Value,
        verbs: &[ScriptVerbDescriptor],
    ) -> Result<Value, Vec<AuthoringDiagnostic>> {
        let links = step_links(program, verbs);
        let mut problems = check_step_links(&self.planned_operations, &links);
        let mut resolved = resolve_refs_in_value(program, &self.resolved_refs, false);
        for StepLink {
            at,
            target_schema,
            given,
        } in links
        {
            let Some(id) = given.as_str().map(EntityId::from) else {
                continue;
            };
            if let Err(missing) = was_there(adapter, before, target_schema, &id) {
                // Steps also take other words for a record, which only the adapter knows.
                if was_there(adapter, &self.working_rom, target_schema, &id).is_ok() {
                    let mut problem = adapter_err_to_diagnostic(missing, "");
                    problem.resource_ref = None;
                    problem.field_path = Some(at);
                    problem.suggested_fix =
                        Some("Use the $ref of the resource that adds it.".into());
                    problems.push(problem);
                }
                continue;
            }
            match self.writes.current_id(adapter, target_schema, &id) {
                None => problems.push(deleted_in_bundle(id.as_str(), target_schema, &at)),
                Some(now) => {
                    if let Some(step) = resolved.pointer_mut(&at) {
                        *step = Value::String(now.0);
                    }
                }
            }
        }
        if problems.is_empty() {
            Ok(resolved)
        } else {
            Err(problems)
        }
    }

    /// Looks at the bundle's scripts again, as what comes after one can say where it runs.
    fn check_scripts(
        &mut self,
        game: (&dyn GameAdapter, &[u8]),
        resources: &[AuthoringResource],
        verbs: &[ScriptVerbDescriptor],
    ) {
        for res in resources {
            let AuthoringResource::Script { program, .. } = res else {
                continue;
            };
            let Some(id) = self.resolved_refs.get(res.resource_ref()) else {
                continue;
            };
            let found = self
                .resolve_steps(game, program, verbs)
                .and_then(|program| {
                    // It was read once already.
                    let Ok(program) = serde_json::from_value(program) else {
                        return Ok(Vec::new());
                    };
                    let id = EntityId::from(id.as_str());
                    let checked = game.0.check_script_links(&self.working_rom, &id, &program);
                    checked.map_err(|err| vec![adapter_err_to_diagnostic(err, "")])
                });
            for mut diagnostic in found.unwrap_or_else(|problems| problems) {
                diagnostic.resource_ref = Some(res.resource_ref().to_string());
                self.diagnostics.push(diagnostic);
            }
        }
    }

    /// Where the record that fitted an upsert's key before the bundle is now, or `None` when none did.
    /// A key that names a record by `$ref` means it as it is now.
    fn find_by_key(
        &self,
        (adapter, before): (&dyn GameAdapter, &[u8]),
        schema_id: &str,
        match_key: &BTreeMap<String, FieldValue>,
        is_ref: bool,
    ) -> Result<Option<EntityId>, Box<AuthoringDiagnostic>> {
        let find = |rom| {
            find_match(adapter, rom, schema_id, match_key)
                .map_err(|err| Box::new(adapter_err_to_diagnostic(err, "")))
        };
        if is_ref {
            return find(&self.working_rom);
        }
        if let Some(found) = find(before)? {
            let now = self.writes.current_id(adapter, schema_id, &found);
            let gone = || Box::new(deleted_in_bundle(found.as_str(), schema_id, "/match_key"));
            return now.map(Some).ok_or_else(gone);
        }
        if find(&self.working_rom)?.is_some() {
            return Err(Box::new(key_fits_only_this_bundle()));
        }
        Ok(None)
    }
}

struct ProbedRevision {
    rev: i64,
    rom: Vec<u8>,
    capabilities: Vec<CapabilityDescriptor>,
    matched: Option<(Arc<dyn GameAdapter>, String)>,
}

async fn probe_revision(
    writer: &crate::runtime::writer::ProjectWriter,
    platform: &dyn PlatformAdapter,
    catalog: &AdapterCatalog,
    project_id: &str,
    rev: Option<i64>,
) -> Result<ProbedRevision, RuntimeError> {
    let (project, rev, rom, base_rom) = writer.read_project_revision(project_id, rev).await?;
    let header = platform
        .probe_header(&rom)
        .map_err(|e| RuntimeError::InvalidParams(e.to_string()))?;
    let base = BaseProvenance {
        sha256: &project.base_blob_sha256,
        rom: base_rom.as_deref().unwrap_or(&rom),
    };
    let capabilities = catalog.resolve_capabilities(&header, &rom, Some(base));
    let matched = match catalog.match_rom(&header, &rom, Some(base)) {
        CatalogMatch::Matched {
            adapter,
            profile_id,
            ..
        } => Some((adapter, profile_id)),
        CatalogMatch::Downgraded { .. } => None,
    };
    Ok(ProbedRevision {
        rev,
        rom,
        capabilities,
        matched,
    })
}

fn authoring_reconcile_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["project_id", "expected_revision", "mode", "resources"],
        "properties": {
            "project_id": {"type": "string", "minLength": 1},
            "request_id": {"type": "string", "minLength": 1},
            "replaces": {"type": "string", "minLength": 1},
            "expected_revision": {"type": "integer", "minimum": 0},
            "mode": {"type": "string", "enum": ["dry_run", "propose"]},
            "resources": {
                "type": "array",
                "minItems": 1,
                "maxItems": MAX_AUTHORING_RESOURCES,
                "items": {
                    "type": "object",
                    "required": ["ref", "kind", "schema_id"],
                    "properties": {
                        "ref": {"type": "string", "minLength": 1},
                        "kind": {"type": "string", "enum": ["asset", "script", "entity"]},
                        "schema_id": {"type": "string", "minLength": 1},
                        "op": {"type": "string", "enum": ["create", "update", "upsert", "delete"]},
                        "id": {},
                        "match_key": {"type": "object"},
                        "fields": {"type": "object"},
                        "spec": {"type": "object"},
                        "program": {"type": "object"}
                    }
                }
            }
        }
    })
}

pub fn register_authoring_commands(
    reg: &mut CommandRegistry,
    platform: Arc<dyn PlatformAdapter>,
    catalog: AdapterCatalog,
) -> Result<(), RuntimeError> {
    register_authoring_commands_with_workspaces(reg, platform, catalog, Arc::default())
}

/// Also answers for projects whose source folder is in `workspaces`.
pub fn register_authoring_commands_with_workspaces(
    reg: &mut CommandRegistry,
    platform: Arc<dyn PlatformAdapter>,
    catalog: AdapterCatalog,
    workspaces: Arc<SourceWorkspaceRegistry>,
) -> Result<(), RuntimeError> {
    let folders = Arc::clone(&workspaces);
    let (p_caps, c_caps) = (Arc::clone(&platform), catalog.clone());
    add(
        reg,
        "authoring_capabilities",
        "List what kinds of records can be created, updated, or deleted, their default values, reference targets, and active capabilities.",
        RiskLevel::ReadOnly,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "rev": {"type": "integer", "minimum": 0}
            }
        }),
        move |p, c| {
            let (platform, catalog) = (Arc::clone(&p_caps), c_caps.clone());
            let folders = Arc::clone(&folders);
            async move {
                let r: ProjectRevParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                validate_rev(r.rev)?;
                if let Some(folder) = workspace::Folder::of(&folders, &r.project_id) {
                    return folder.capabilities(&c, r).await;
                }
                let probed =
                    probe_revision(&c.writer, &*platform, &catalog, &r.project_id, r.rev).await?;
                let (profile_id, schemas) = match probed.matched {
                    Some((adapter, profile_id)) => {
                        let list = adapter
                            .schemas_for_rom(&probed.rom)
                            .into_iter()
                            .map(SchemaAuthoringCapability::from)
                            .collect();
                        (Some(profile_id), list)
                    }
                    None => (None, Vec::new()),
                };
                to_json(&AuthoringCapabilitiesResponse {
                    project_id: r.project_id,
                    rev: probed.rev,
                    profile_id,
                    capabilities: probed.capabilities,
                    schemas,
                    asset_constraints: asset_constraints(),
                })
            }
        },
    )?;

    let folders = Arc::clone(&workspaces);
    let (p_verbs, c_verbs) = (Arc::clone(&platform), catalog.clone());
    add(
        reg,
        "script_verbs",
        "List the script actions this game supports, with their argument kinds and availability.",
        RiskLevel::ReadOnly,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "rev": {"type": "integer", "minimum": 0}
            }
        }),
        move |p, c| {
            let (platform, catalog) = (Arc::clone(&p_verbs), c_verbs.clone());
            let folders = Arc::clone(&folders);
            async move {
                let r: ProjectRevParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                validate_rev(r.rev)?;
                if let Some(folder) = workspace::Folder::of(&folders, &r.project_id) {
                    return folder.script_verbs(&c, r).await;
                }
                let probed =
                    probe_revision(&c.writer, &*platform, &catalog, &r.project_id, r.rev).await?;
                let (profile_id, verbs) = match probed.matched {
                    Some((adapter, profile_id)) => (Some(profile_id), adapter.script_verbs()),
                    None => (None, Vec::new()),
                };
                to_json(&ScriptVerbsResponse {
                    project_id: r.project_id,
                    rev: probed.rev,
                    profile_id,
                    verbs,
                })
            }
        },
    )?;

    add(
        reg,
        "authoring_reconcile",
        "Check or suggest a bundle of related assets, scripts, and records in dependency order. Use mode \"dry_run\" to validate with no writes, or \"propose\" to create one suggestion for the person to approve in Cartridge. A project with a source folder takes only \"dry_run\", and gets a diff for each file.",
        RiskLevel::StageProposal,
        authoring_reconcile_schema(),
        move |p, c| {
            let (platform, catalog) = (Arc::clone(&platform), catalog.clone());
            let workspaces = Arc::clone(&workspaces);
            async move {
                let r: AuthoringReconcileParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                if let Some(ref replaces) = r.replaces {
                    require_non_empty(replaces, "replaces")?;
                }
                let mut bundle = AuthoringBundle {
                    expected_revision: r.expected_revision,
                    mode: r.mode,
                    resources: r.resources,
                };
                let order = plan_bundle(&bundle)?;
                if let Some(folder) = workspace::Folder::of(&workspaces, &r.project_id) {
                    return folder.reconcile(&c, r.project_id, bundle, order).await;
                }

                let request_id = match bundle.mode {
                    ReconcileMode::DryRun => None,
                    ReconcileMode::Propose => {
                        let req = r
                            .request_id
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty());
                        match req {
                            Some(id) => {
                                c.writer
                                    .check_version(&r.project_id, id, bundle.expected_revision)
                                    .await?;
                                Some(id.to_string())
                            }
                            None => {
                                return Err(validation_err(vec![diag_error(
                                    "MISSING_REQUEST_ID",
                                    None,
                                    Some("/request_id".into()),
                                    "mode \"propose\" requires a non-empty request_id.",
                                    BTreeMap::new(),
                                    "Provide a unique request_id when calling authoring_reconcile with mode=\"propose\".",
                                )]));
                            }
                        }
                    }
                };

                let game = read_matched_revision(
                    &c.writer,
                    &*platform,
                    &catalog,
                    &r.project_id,
                    Some(bundle.expected_revision),
                )
                .await?;
                for resource in &mut bundle.resources {
                    let kind = resource.schema_id_mut();
                    *kind = game.adapter.canonical_schema_id(kind).to_owned();
                }
                let base = game.base();
                let mut state = ReconcileState::new(game.rom.clone());
                let adapter = &*game.adapter;
                let adapter_verbs = game.adapter.script_verbs();
                let mut resolved_order = Vec::with_capacity(order.len());

                for idx in order {
                    let Some(res) = bundle.resources.get(idx) else {
                        continue;
                    };
                    let res_ref = res.resource_ref().to_string();
                    resolved_order.push(res_ref.clone());

                    let mut dep_diags = Vec::new();
                    let dep_refs = collect_resource_refs(res, idx, &mut dep_diags);
                    if dep_refs
                        .iter()
                        .any(|(target, _)| state.failed_refs.contains(target))
                    {
                        state.failed_refs.insert(res_ref);
                        continue;
                    }

                    match res {
                        AuthoringResource::Asset {
                            schema_id,
                            id,
                            spec,
                            ..
                        } => {
                            let entity_id = id.as_deref().map(EntityId::from);
                            match game.adapter.stage_asset(
                                &state.working_rom,
                                schema_id,
                                entity_id.as_ref(),
                                spec,
                                Some(base),
                            ) {
                                Ok(staged) => state.apply_staged(res, "asset", staged, adapter, None),
                                Err(err) => {
                                    state
                                        .diagnostics
                                        .push(adapter_err_to_diagnostic(err, &res_ref));
                                    state.failed_refs.insert(res_ref);
                                }
                            }
                        }
                        AuthoringResource::Script {
                            schema_id,
                            id,
                            program,
                            ..
                        } => {
                            let before = (adapter, &game.rom[..]);
                            let resolved = state.resolve_steps(before, program, &adapter_verbs);
                            let resolved_prog = match resolved {
                                Ok(resolved) => resolved,
                                Err(problems) => {
                                    for mut problem in problems {
                                        problem.resource_ref = Some(res_ref.clone());
                                        state.diagnostics.push(problem);
                                    }
                                    state.failed_refs.insert(res_ref);
                                    continue;
                                }
                            };
                            let parsed_prog: ScriptProgram =
                                match serde_json::from_value(resolved_prog) {
                                    Ok(prog) => prog,
                                    Err(e) => {
                                        state.diagnostics.push(diag_error(
                                            "INVALID_SCRIPT_PROGRAM",
                                            Some(res_ref.clone()),
                                            Some(format!("/resources/{idx}/program")),
                                            format!("Invalid script program: {e}"),
                                            BTreeMap::new(),
                                            "Provide a valid ScriptProgram with entry and blocks.",
                                        ));
                                        state.failed_refs.insert(res_ref);
                                        continue;
                                    }
                                };
                            let script_diags =
                                validate_script_program(&parsed_prog, &adapter_verbs);
                            let script_has_err = script_diags
                                .iter()
                                .any(|d| d.severity == DiagnosticSeverity::Error);
                            for mut d in script_diags {
                                d.resource_ref = Some(res_ref.clone());
                                state.diagnostics.push(d);
                            }
                            if script_has_err {
                                state.failed_refs.insert(res_ref);
                                continue;
                            }
                            let entity_id = id.as_deref().map(EntityId::from);
                            match game.adapter.stage_script(
                                &state.working_rom,
                                schema_id,
                                entity_id.as_ref(),
                                &parsed_prog,
                                Some(base),
                            ) {
                                Ok(staged) => state.apply_staged(res, "script", staged, adapter, None),
                                Err(err) => {
                                    state
                                        .diagnostics
                                        .push(adapter_err_to_diagnostic(err, &res_ref));
                                    state.failed_refs.insert(res_ref);
                                }
                            }
                        }
                        AuthoringResource::Entity {
                            op,
                            schema_id,
                            id,
                            match_key,
                            fields,
                            ..
                        } => {
                            let before_len = state.diagnostics.len();
                            let parsed_id = parse_entity_id(
                                id,
                                &state.resolved_refs,
                                &res_ref,
                                idx,
                                &mut state.diagnostics,
                            );
                            let mut parsed_match = parse_field_map(
                                match_key,
                                &state.resolved_refs,
                                &res_ref,
                                &format!("/resources/{idx}/match_key"),
                                &mut state.diagnostics,
                            );
                            let parsed_fields = parse_field_map(
                                fields,
                                &state.resolved_refs,
                                &res_ref,
                                &format!("/resources/{idx}/fields"),
                                &mut state.diagnostics,
                            );
                            if state.diagnostics.len() > before_len {
                                state.failed_refs.insert(res_ref);
                                continue;
                            }
                            let key_id = match_key.get("id");
                            let planned = &state.planned_operations;
                            let mut kinds =
                                check_ref_kinds(planned, (id.as_ref(), key_id), schema_id);
                            for given in [(match_key, "/match_key"), (fields, "/fields")] {
                                kinds = kinds.and_then(|()| {
                                    check_field_refs(planned, adapter, schema_id, given)
                                });
                            }
                            if let Err(mut diagnostic) = kinds {
                                diagnostic.resource_ref = Some(res_ref.clone());
                                state.diagnostics.push(*diagnostic);
                                state.failed_refs.insert(res_ref);
                                continue;
                            }
                            // Ids given here mean the records as they were before the bundle.
                            let parsed_id = match (op, parsed_id) {
                                (EntityOp::Update | EntityOp::Delete, Some(given)) => {
                                    let is_ref = id.as_ref().is_some_and(is_ref);
                                    let game = (adapter, &game.rom[..]);
                                    match state.find_given(game, schema_id, given, is_ref) {
                                        Ok(id) => Some(id),
                                        Err(mut diagnostic) => {
                                            diagnostic.resource_ref = Some(res_ref.clone());
                                            state.diagnostics.push(*diagnostic);
                                            state.failed_refs.insert(res_ref);
                                            continue;
                                        }
                                    }
                                }
                                (_, given) => given,
                            };
                            let mut found = None;
                            if *op == EntityOp::Upsert {
                                read_links_in_key(adapter.schemas(), schema_id, &mut parsed_match);
                                let is_ref = match_key.get("id").is_some_and(is_ref);
                                let game = (adapter, &game.rom[..]);
                                match state.find_by_key(game, schema_id, &parsed_match, is_ref) {
                                    Ok(id) => found = id,
                                    Err(mut diagnostic) => {
                                        diagnostic.resource_ref = Some(res_ref.clone());
                                        state.diagnostics.push(*diagnostic);
                                        state.failed_refs.insert(res_ref);
                                        continue;
                                    }
                                }
                            }

                            let (resolved_op, mutation) = match (op, parsed_id) {
                                (EntityOp::Create, id) => (
                                    "create",
                                    AuthoringMutation::Create {
                                        schema_id: schema_id.clone(),
                                        id,
                                        fields: parsed_fields,
                                    },
                                ),
                                (EntityOp::Update, Some(id)) => (
                                    "update",
                                    AuthoringMutation::Update {
                                        schema_id: schema_id.clone(),
                                        id,
                                        changes: parsed_fields,
                                    },
                                ),
                                (EntityOp::Delete, Some(id)) => (
                                    "delete",
                                    AuthoringMutation::Delete {
                                        schema_id: schema_id.clone(),
                                        id,
                                    },
                                ),
                                (EntityOp::Update | EntityOp::Delete, None) => {
                                    state.failed_refs.insert(res_ref);
                                    continue;
                                }
                                (EntityOp::Upsert, _) => resolve_upsert_mutation(
                                    schema_id,
                                    found,
                                    parsed_match,
                                    parsed_fields,
                                ),
                            };

                            let deleted = state.writes.deleted();
                            if let Some(mut unclear) =
                                adapter.check_after_deletes(&state.working_rom, deleted, &mutation)
                            {
                                unclear.resource_ref = Some(res_ref.clone());
                                state.diagnostics.push(unclear);
                                state.failed_refs.insert(res_ref);
                                continue;
                            }

                            match game.adapter.validate_mutation(
                                &state.working_rom,
                                &mutation,
                                Some(base),
                            ) {
                                Ok(val_diags) => {
                                    let val_has_err = val_diags
                                        .iter()
                                        .any(|d| d.severity == DiagnosticSeverity::Error);
                                    for mut d in val_diags {
                                        d.resource_ref = Some(res_ref.clone());
                                        state.diagnostics.push(d);
                                    }
                                    if val_has_err {
                                        state.failed_refs.insert(res_ref);
                                        continue;
                                    }
                                }
                                Err(err) => {
                                    state
                                        .diagnostics
                                        .push(adapter_err_to_diagnostic(err, &res_ref));
                                    state.failed_refs.insert(res_ref);
                                    continue;
                                }
                            }

                            match game.adapter.stage_authoring_mutation(
                                &state.working_rom,
                                &mutation,
                                Some(base),
                            ) {
                                Ok(mut staged) => {
                                    // The caller knows a deleted record by the id it sent.
                                    if let (EntityOp::Delete, Some(Value::String(given))) =
                                        (op, id)
                                    {
                                        staged.resolved_id.clone_from(given);
                                    }
                                    state.apply_staged(
                                        res,
                                        resolved_op,
                                        staged,
                                        adapter,
                                        Some(&mutation),
                                    )
                                }
                                Err(err) => {
                                    state
                                        .diagnostics
                                        .push(adapter_err_to_diagnostic(err, &res_ref));
                                    state.failed_refs.insert(res_ref);
                                }
                            }
                        }
                    }
                }

                state.check_scripts((adapter, &game.rom), &bundle.resources, &adapter_verbs);
                let patches = state.writes.merged(&game.rom, &state.working_rom);
                let is_error = |d: &AuthoringDiagnostic| d.severity == DiagnosticSeverity::Error;
                if patches.is_empty() && !state.diagnostics.iter().any(is_error) {
                    let mut nothing = diag_error(
                        "NOTHING_TO_CHANGE",
                        None,
                        Some("/resources".into()),
                        "The game already has everything in this bundle.",
                        BTreeMap::new(),
                        "There is nothing to suggest.",
                    );
                    if bundle.mode == ReconcileMode::DryRun {
                        nothing.severity = DiagnosticSeverity::Info;
                    }
                    state.diagnostics.push(nothing);
                }
                let mut has_errors = state.diagnostics.iter().any(is_error);
                if !has_errors && !patches.is_empty() {
                    if let Err(err) =
                        refuse_unrecognised(&*platform, &catalog, &state.working_rom, base)
                    {
                        state.diagnostics.push(diag_error(
                            "ROM_RECOGNITION_LOST",
                            None,
                            None,
                            err.to_string(),
                            BTreeMap::new(),
                            "Remove the resource that overwrites ROM header or signature bytes.",
                        ));
                        has_errors = true;
                    }
                }

                let patch_count = patches.len();
                let bytes_changed = patches
                    .iter()
                    .fold(0usize, |acc, p| acc.saturating_add(p.bytes.len()));

                match bundle.mode {
                    ReconcileMode::DryRun => to_json(&AuthoringReconcileResponse {
                        project_id: r.project_id,
                        rev: game.rev,
                        mode: ReconcileMode::DryRun,
                        ok: !has_errors,
                        resolved_order,
                        resolved_refs: state.resolved_refs,
                        planned_operations: state.planned_operations,
                        patch_count,
                        bytes_changed,
                        diagnostics: state.diagnostics,
                        proposal: None,
                    }),
                    ReconcileMode::Propose => {
                        if has_errors {
                            return Err(validation_err(state.diagnostics));
                        }
                        let req_id = request_id.ok_or_else(|| {
                            RuntimeError::Internal("missing validated request_id".into())
                        })?;
                        let summary = format!(
                            "Authoring bundle ({} resource(s): {})",
                            state.planned_operations.len(),
                            resolved_order.join(", ")
                        );
                        let patch_json = serde_json::to_string(&ProposalPayload::BytePatches {
                            patches,
                            schema_id: None,
                            entity_id: None,
                            fields: None,
                            edits: None,
                            what_changes: Some(summary),
                            parts: None,
                        })
                        .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                        let prop = c
                            .writer
                            .propose(ProposalDraft {
                                id: proposal_id(&r.project_id, &req_id),
                                project_id: r.project_id.clone(),
                                request_id: req_id,
                                expected_revision: bundle.expected_revision,
                                patch_json,
                                replaces: r.replaces,
                            })
                            .await?;
                        to_json(&AuthoringReconcileResponse {
                            project_id: r.project_id,
                            rev: game.rev,
                            mode: ReconcileMode::Propose,
                            ok: true,
                            resolved_order,
                            resolved_refs: state.resolved_refs,
                            planned_operations: state.planned_operations,
                            patch_count,
                            bytes_changed,
                            diagnostics: state.diagnostics,
                            proposal: Some(prop),
                        })
                    }
                }
            }
        },
    )
}

#[cfg(test)]
#[path = "authoring_tests.rs"]
mod tests;
