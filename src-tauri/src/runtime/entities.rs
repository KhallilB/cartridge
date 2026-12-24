use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{de::Error as _, Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};

use crate::persistence::store::PersistenceError as Pe;
use crate::runtime::project::layer1_capabilities;
use crate::runtime::registry::{add, parse, to_json, CommandRegistry, RiskLevel, RuntimeError};
use crate::runtime::writer::{proposal_id, ProposalDraft, ProposalPayload};
use crate::sdk::{
    AdapterError, BaseProvenance, CapabilityDescriptor, CapabilityKind, EntityId, EntityRecord,
    EntitySchema, EntitySummary, FieldLimit, FieldValue, GameAdapter, NameEntry, PlatformAdapter,
    ProfileMatch, RomHeader, StagedEdit,
};

pub const DEFAULT_ENTITY_SEARCH_LIMIT: usize = 50;
pub const MAX_ENTITY_SEARCH_LIMIT: usize = 100;
/// Matches the search page size, so one page of ids fits one batch.
pub const MAX_ENTITY_BATCH_IDS: usize = MAX_ENTITY_SEARCH_LIMIT;
pub const MAX_ENTITY_BATCH_EDITS: usize = 100;
pub const MAX_ENTITY_BATCH_RESPONSE_BYTES: usize = 1024 * 1024;

/// Game-agnostic catalog of Layer 2/3 adapters; add games without modifying `runtime/`.
#[derive(Clone, Default)]
pub struct AdapterCatalog {
    adapters: Vec<Arc<dyn GameAdapter>>,
}

pub enum CatalogMatch {
    Matched {
        adapter: Arc<dyn GameAdapter>,
        profile_id: String,
        title: String,
        capabilities: Vec<CapabilityDescriptor>,
    },
    Downgraded {
        reason: String,
    },
}

impl AdapterCatalog {
    pub fn new(adapters: Vec<Arc<dyn GameAdapter>>) -> Self {
        Self { adapters }
    }

    pub fn match_rom(
        &self,
        header: &RomHeader,
        rom: &[u8],
        base: Option<BaseProvenance<'_>>,
    ) -> CatalogMatch {
        let mut first_reason: Option<String> = None;
        for adapter in &self.adapters {
            match adapter.match_rom_with_base(header, rom, base) {
                ProfileMatch::Matched {
                    profile_id,
                    title,
                    capabilities,
                } => {
                    return CatalogMatch::Matched {
                        adapter: Arc::clone(adapter),
                        profile_id,
                        title,
                        capabilities,
                    };
                }
                ProfileMatch::DowngradedToLayer1 { reason } => {
                    let specific = !reason.starts_with("game code mismatch");
                    if first_reason.is_none()
                        || (specific
                            && first_reason
                                .as_deref()
                                .is_some_and(|r| r.starts_with("game code mismatch")))
                    {
                        first_reason = Some(reason);
                    }
                }
            }
        }
        CatalogMatch::Downgraded {
            reason: first_reason.unwrap_or_else(|| "no Layer 2 game profile matched".into()),
        }
    }

    /// Merges matched adapter capabilities over Layer 1 defaults or attaches the downgrade reason.
    pub fn resolve_capabilities(
        &self,
        header: &RomHeader,
        rom: &[u8],
        base: Option<BaseProvenance<'_>>,
    ) -> Vec<CapabilityDescriptor> {
        let mut caps = layer1_capabilities();
        match self.match_rom(header, rom, base) {
            CatalogMatch::Matched { capabilities, .. } => {
                for incoming in capabilities {
                    if let Some(slot) = caps.iter_mut().find(|c| c.kind == incoming.kind) {
                        *slot = incoming;
                    } else {
                        caps.push(incoming);
                    }
                }
            }
            CatalogMatch::Downgraded { reason } => {
                for cap in &mut caps {
                    if matches!(
                        cap.kind,
                        CapabilityKind::EntityRead
                            | CapabilityKind::EntityEdit
                            | CapabilityKind::MapView
                    ) && !cap.available
                    {
                        cap.reason = Some(reason.clone());
                    }
                }
            }
        }
        caps
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitySchemasResponse {
    pub project_id: String,
    pub rev: i64,
    pub profile_id: String,
    pub schemas: Vec<EntitySchema>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitySearchResponse {
    pub project_id: String,
    pub rev: i64,
    pub schema_id: String,
    pub items: Vec<EntitySummary>,
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
    pub truncated: bool,
    pub next_offset: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityGetResponse {
    pub project_id: String,
    pub rev: i64,
    pub record: EntityRecord,
    /// Field name to the name behind its number; unnamed fields are absent.
    pub names: BTreeMap<String, String>,
    /// Only limits this record adds to its schema's.
    pub limits: BTreeMap<String, FieldLimit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityGetBatchResponse {
    pub project_id: String,
    pub rev: i64,
    pub records: Vec<EntityRecord>,
    /// In record order.
    pub names: Vec<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityNamesResponse {
    pub project_id: String,
    pub rev: i64,
    pub list: String,
    pub names: Vec<NameEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntitySchemasParams {
    project_id: String,
    rev: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntitySearchParams {
    project_id: String,
    schema_id: String,
    query: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
    rev: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntityGetParams {
    project_id: String,
    schema_id: String,
    entity_id: String,
    rev: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntityGetBatchParams {
    project_id: String,
    schema_id: String,
    entity_ids: Vec<String>,
    rev: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntityNamesParams {
    project_id: String,
    list: String,
    rev: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntityProposeParams {
    project_id: String,
    request_id: String,
    expected_revision: i64,
    schema_id: String,
    entity_id: String,
    #[serde(deserialize_with = "typed_fields")]
    fields: BTreeMap<String, FieldValue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntityEditItem {
    schema_id: String,
    entity_id: String,
    #[serde(deserialize_with = "typed_fields")]
    fields: BTreeMap<String, FieldValue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntityBatchProposeParams {
    project_id: String,
    request_id: String,
    expected_revision: i64,
    edits: Vec<EntityEditItem>,
}

const FIELD_EXAMPLE: &str = r#"{"kind": "u8", "value": 20}"#;

/// Tells agents the shape of `fields`, since `kind` depends on the game's own schema.
fn fields_schema() -> Value {
    json!({
        "type": "object", "minProperties": 1,
        "description": format!(
            "New values by field name. Write each as {FIELD_EXAMPLE}, using the kind entity_get shows for that field."
        ),
        "additionalProperties": {
            "type": "object", "additionalProperties": false, "required": ["kind", "value"],
            "properties": {"kind": {"type": "string"}, "value": {}}
        }
    })
}

/// Names the field in each error, so an agent can correct it without another lookup.
fn typed_fields<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<BTreeMap<String, FieldValue>, D::Error> {
    BTreeMap::<String, Value>::deserialize(input)?
        .into_iter()
        .map(|(name, raw)| {
            if raw.get("kind").is_none() || raw.get("value").is_none() {
                return Err(D::Error::custom(format!(
                    "field {name} must be written as {FIELD_EXAMPLE}, using the kind entity_get shows for it"
                )));
            }
            let typed = serde_json::from_value(raw)
                .map_err(|e| D::Error::custom(format!("field {name}: {e}")))?;
            Ok((name, typed))
        })
        .collect()
}

pub fn register_entity_commands(
    reg: &mut CommandRegistry,
    platform: Arc<dyn PlatformAdapter>,
    catalog: AdapterCatalog,
) -> Result<(), RuntimeError> {
    let p_schemas = Arc::clone(&platform);
    let c_schemas = catalog.clone();
    add(
        reg,
        "entity_schemas",
        "List entity schemas exposed by the matched Layer 2/3 game adapter",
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
            let platform = Arc::clone(&p_schemas);
            let catalog = c_schemas.clone();
            async move {
                let r: EntitySchemasParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                validate_rev(r.rev)?;
                let (proj, rev, rom, base_rom) =
                    c.writer.read_project_revision(&r.project_id, r.rev).await?;
                let base_slice = base_rom.as_deref().unwrap_or(&rom);
                let (adapter, profile_id, _) = match_for_command(
                    "entity_schemas",
                    &*platform,
                    &catalog,
                    &rom,
                    BaseProvenance {
                        sha256: &proj.base_blob_sha256,
                        rom: base_slice,
                    },
                )?;
                to_json(&EntitySchemasResponse {
                    project_id: r.project_id,
                    rev,
                    profile_id,
                    schemas: adapter.schemas().to_vec(),
                })
            }
        },
    )?;

    let p_search = Arc::clone(&platform);
    let c_search = catalog.clone();
    add(
        reg,
        "entity_search",
        "Search and paginate entities for a schema on a verified project revision",
        RiskLevel::ReadOnly,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "schema_id"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "schema_id": {"type": "string", "minLength": 1},
                "query": {"type": "string"},
                "offset": {"type": "integer", "minimum": 0},
                "limit": {"type": "integer", "minimum": 1, "maximum": MAX_ENTITY_SEARCH_LIMIT},
                "rev": {"type": "integer", "minimum": 0}
            }
        }),
        move |p, c| {
            let platform = Arc::clone(&p_search);
            let catalog = c_search.clone();
            async move {
                let r: EntitySearchParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                require_non_empty(&r.schema_id, "schema_id")?;
                validate_rev(r.rev)?;
                let limit = r.limit.unwrap_or(DEFAULT_ENTITY_SEARCH_LIMIT);
                if limit == 0 || limit > MAX_ENTITY_SEARCH_LIMIT {
                    return Err(RuntimeError::InvalidParams(format!(
                        "limit must be in 1..={MAX_ENTITY_SEARCH_LIMIT}"
                    )));
                }
                let offset = r.offset.unwrap_or(0);
                let (proj, rev, rom, base_rom) =
                    c.writer.read_project_revision(&r.project_id, r.rev).await?;
                let base_slice = base_rom.as_deref().unwrap_or(&rom);
                let (adapter, _, _) = match_for_command(
                    "entity_search",
                    &*platform,
                    &catalog,
                    &rom,
                    BaseProvenance {
                        sha256: &proj.base_blob_sha256,
                        rom: base_slice,
                    },
                )?;
                let all = adapter
                    .list_entities(&rom, &r.schema_id)
                    .map_err(|e| map_adapter_error("entity_search", e))?;
                let needle = r
                    .query
                    .as_deref()
                    .map(str::trim)
                    .filter(|q| !q.is_empty())
                    .map(str::to_lowercase);
                let mut total = 0usize;
                let mut items = Vec::with_capacity(limit.min(all.len()));
                let mut truncated = false;
                for item in all {
                    if let Some(ref q) = needle {
                        let matches = item.label.to_lowercase().contains(q)
                            || item.id.as_str().to_lowercase().contains(q);
                        if !matches {
                            continue;
                        }
                    }
                    if total >= offset {
                        if items.len() < limit {
                            items.push(item);
                        } else {
                            truncated = true;
                        }
                    }
                    total = total.saturating_add(1);
                }
                let next_offset = if truncated {
                    offset.checked_add(items.len())
                } else {
                    None
                };
                to_json(&EntitySearchResponse {
                    project_id: r.project_id,
                    rev,
                    schema_id: r.schema_id,
                    items,
                    total,
                    offset,
                    limit,
                    truncated,
                    next_offset,
                })
            }
        },
    )?;

    let p_get = Arc::clone(&platform);
    let c_get = catalog.clone();
    add(
        reg,
        "entity_get",
        "Read one typed entity record from a verified project revision",
        RiskLevel::ReadOnly,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "schema_id", "entity_id"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "schema_id": {"type": "string", "minLength": 1},
                "entity_id": {"type": "string", "minLength": 1},
                "rev": {"type": "integer", "minimum": 0}
            }
        }),
        move |p, c| {
            let platform = Arc::clone(&p_get);
            let catalog = c_get.clone();
            async move {
                let r: EntityGetParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                require_non_empty(&r.schema_id, "schema_id")?;
                require_non_empty(&r.entity_id, "entity_id")?;
                validate_rev(r.rev)?;
                let (proj, rev, rom, base_rom) =
                    c.writer.read_project_revision(&r.project_id, r.rev).await?;
                let base_slice = base_rom.as_deref().unwrap_or(&rom);
                let (adapter, _, _) = match_for_command(
                    "entity_get",
                    &*platform,
                    &catalog,
                    &rom,
                    BaseProvenance {
                        sha256: &proj.base_blob_sha256,
                        rom: base_slice,
                    },
                )?;
                let view = adapter
                    .view_entity(&rom, &r.schema_id, &EntityId::from(r.entity_id))
                    .map_err(|e| map_adapter_error("entity_get", e))?;
                to_json(&EntityGetResponse {
                    project_id: r.project_id,
                    rev,
                    record: view.record,
                    names: view.names,
                    limits: view.limits,
                })
            }
        },
    )?;

    let (p_reads, c_reads) = (Arc::clone(&platform), catalog.clone());
    add(
        reg,
        "entity_get_batch",
        "Read several typed entity records of one schema from a verified project revision",
        RiskLevel::ReadOnly,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "schema_id", "entity_ids"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "schema_id": {"type": "string", "minLength": 1},
                "entity_ids": {
                    "type": "array", "minItems": 1, "maxItems": MAX_ENTITY_BATCH_IDS,
                    "items": {"type": "string", "minLength": 1}
                },
                "rev": {"type": "integer", "minimum": 0}
            }
        }),
        move |p, c| {
            let platform = Arc::clone(&p_reads);
            let catalog = c_reads.clone();
            async move {
                let r: EntityGetBatchParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                require_non_empty(&r.schema_id, "schema_id")?;
                validate_rev(r.rev)?;
                if !(1..=MAX_ENTITY_BATCH_IDS).contains(&r.entity_ids.len()) {
                    return Err(RuntimeError::InvalidParams(format!(
                        "entity_ids must hold 1..={MAX_ENTITY_BATCH_IDS} ids"
                    )));
                }
                let (proj, rev, rom, base_rom) =
                    c.writer.read_project_revision(&r.project_id, r.rev).await?;
                let base_slice = base_rom.as_deref().unwrap_or(&rom);
                let (adapter, _, _) = match_for_command(
                    "entity_get_batch",
                    &*platform,
                    &catalog,
                    &rom,
                    BaseProvenance {
                        sha256: &proj.base_blob_sha256,
                        rom: base_slice,
                    },
                )?;
                let ids: Vec<_> = r.entity_ids.into_iter().map(EntityId::from).collect();
                let views = adapter.view_entities(&rom, &r.schema_id, &ids);
                let named = collect_records(views.map(|view| {
                    view.map(|v| (v.record, v.names))
                        .map_err(|e| map_adapter_error("entity_get_batch", e))
                }))?;
                let (records, names) = named.into_iter().unzip();
                to_json(&EntityGetBatchResponse {
                    project_id: r.project_id,
                    rev,
                    records,
                    names,
                })
            }
        },
    )?;

    let (p_names, c_names) = (Arc::clone(&platform), catalog.clone());
    add(
        reg,
        "entity_names",
        "List the names behind a field's numbers, using a list id from entity_schemas (display.names)",
        RiskLevel::ReadOnly,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "list"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "list": {"type": "string", "minLength": 1},
                "rev": {"type": "integer", "minimum": 0}
            }
        }),
        move |p, c| {
            let platform = Arc::clone(&p_names);
            let catalog = c_names.clone();
            async move {
                let r: EntityNamesParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                require_non_empty(&r.list, "list")?;
                validate_rev(r.rev)?;
                let (proj, rev, rom, base_rom) =
                    c.writer.read_project_revision(&r.project_id, r.rev).await?;
                let base_slice = base_rom.as_deref().unwrap_or(&rom);
                let (adapter, _, _) = match_for_command(
                    "entity_names",
                    &*platform,
                    &catalog,
                    &rom,
                    BaseProvenance {
                        sha256: &proj.base_blob_sha256,
                        rom: base_slice,
                    },
                )?;
                let names = adapter
                    .name_list(&rom, &r.list)
                    .map_err(|e| map_adapter_error("entity_names", e))?;
                let names = collect_within_budget(names.into_iter().map(Ok), || {
                    format!("name list exceeds {MAX_ENTITY_BATCH_RESPONSE_BYTES} bytes")
                })?;
                to_json(&EntityNamesResponse {
                    project_id: r.project_id,
                    rev,
                    list: r.list,
                    names,
                })
            }
        },
    )?;

    let (p_batch, c_batch) = (Arc::clone(&platform), catalog.clone());
    add(
        reg,
        "entity_propose",
        "Stage typed entity field edits into a pending byte-patch proposal",
        RiskLevel::StageProposal,
        json!({
            "type": "object", "additionalProperties": false,
            "required": ["project_id", "request_id", "expected_revision", "schema_id", "entity_id", "fields"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1}, "request_id": {"type": "string", "minLength": 1},
                "expected_revision": {"type": "integer", "minimum": 0}, "schema_id": {"type": "string", "minLength": 1},
                "entity_id": {"type": "string", "minLength": 1}, "fields": fields_schema()
            }
        }),
        move |p, c| {
            let (platform, catalog) = (Arc::clone(&platform), catalog.clone());
            async move {
                let r: EntityProposeParams = parse(p)?;
                for (val, name) in [
                    (&r.project_id, "project_id"),
                    (&r.request_id, "request_id"),
                    (&r.schema_id, "schema_id"),
                    (&r.entity_id, "entity_id"),
                ] {
                    require_non_empty(val, name)?;
                }
                validate_rev(Some(r.expected_revision))?;
                if r.fields.is_empty() {
                    return Err(RuntimeError::InvalidParams(
                        "fields must be non-empty".into(),
                    ));
                }
                let (proj, rev, rom, base_rom) =
                    c.writer.read_project_revision(&r.project_id, None).await?;
                if rev != r.expected_revision {
                    return Err(RuntimeError::Persistence(Pe::RevisionConflict {
                        expected: r.expected_revision,
                        observed: rev,
                    }));
                }
                let base = BaseProvenance {
                    sha256: &proj.base_blob_sha256,
                    rom: base_rom.as_deref().unwrap_or(&rom),
                };
                let (adapter, _, caps) =
                    match_for_command("entity_propose", &*platform, &catalog, &rom, base)?;
                let edit_cap = caps.iter().find(|c| c.kind == CapabilityKind::EntityEdit);
                if !edit_cap.is_some_and(|c| c.available) {
                    let why = edit_cap
                        .and_then(|c| c.reason.as_deref())
                        .unwrap_or("unavailable");
                    return Err(RuntimeError::CapabilityDenied {
                        command: "entity_propose".into(),
                        missing: format!("entity_edit ({why})"),
                    });
                }
                let edit = StagedEdit {
                    schema_id: r.schema_id,
                    id: EntityId::from(r.entity_id),
                    changes: r.fields,
                };
                let patches = adapter
                    .stage_edit_with_base(&rom, &edit, Some(base))
                    .map_err(|e| map_adapter_error("entity_propose", e))?;
                if patches.is_empty() {
                    return Err(RuntimeError::InvalidParams(
                        "edit produced no changes".into(),
                    ));
                }
                let patch_json = serde_json::to_string(&ProposalPayload::BytePatches {
                    patches,
                    schema_id: Some(edit.schema_id),
                    entity_id: Some(edit.id.0),
                    fields: Some(edit.changes),
                })
                .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                let prop = c
                    .writer
                    .propose(ProposalDraft {
                        id: proposal_id(&r.project_id, &r.request_id),
                        project_id: r.project_id,
                        request_id: r.request_id,
                        expected_revision: r.expected_revision,
                        patch_json,
                    })
                    .await?;
                to_json(&prop)
            }
        },
    )?;

    add(
        reg,
        "entity_batch_propose",
        "Atomically validate and stage multiple non-overlapping entity edits into one proposal",
        RiskLevel::StageProposal,
        json!({
            "type": "object", "additionalProperties": false,
            "required": ["project_id", "request_id", "expected_revision", "edits"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1}, "request_id": {"type": "string", "minLength": 1},
                "expected_revision": {"type": "integer", "minimum": 0},
                "edits": {"type": "array", "minItems": 1, "maxItems": MAX_ENTITY_BATCH_EDITS, "items": {"type": "object", "additionalProperties": false, "required": ["schema_id", "entity_id", "fields"], "properties": {"schema_id": {"type": "string", "minLength": 1}, "entity_id": {"type": "string", "minLength": 1}, "fields": fields_schema()}}}
            }
        }),
        move |p, c| {
            let (platform, catalog) = (Arc::clone(&p_batch), c_batch.clone());
            async move {
                let r: EntityBatchProposeParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                require_non_empty(&r.request_id, "request_id")?;
                validate_rev(Some(r.expected_revision))?;
                if !(1..=MAX_ENTITY_BATCH_EDITS).contains(&r.edits.len()) {
                    return Err(RuntimeError::InvalidParams(format!(
                        "edits must hold 1..={MAX_ENTITY_BATCH_EDITS} items"
                    )));
                }
                let edits = merge_edits(r.edits)?;
                let (proj, rev, rom, base_rom) =
                    c.writer.read_project_revision(&r.project_id, None).await?;
                if rev != r.expected_revision {
                    return Err(RuntimeError::Persistence(Pe::RevisionConflict {
                        expected: r.expected_revision,
                        observed: rev,
                    }));
                }
                let base = BaseProvenance {
                    sha256: &proj.base_blob_sha256,
                    rom: base_rom.as_deref().unwrap_or(&rom),
                };
                let (adapter, _, caps) =
                    match_for_command("entity_batch_propose", &*platform, &catalog, &rom, base)?;
                let edit_cap = caps.iter().find(|c| c.kind == CapabilityKind::EntityEdit);
                if !edit_cap.is_some_and(|c| c.available) {
                    let why = edit_cap
                        .and_then(|c| c.reason.as_deref())
                        .unwrap_or("unavailable");
                    return Err(RuntimeError::CapabilityDenied {
                        command: "entity_batch_propose".into(),
                        missing: format!("entity_edit ({why})"),
                    });
                }
                let patches = adapter
                    .stage_edits_with_base(&rom, &edits, Some(base))
                    .map_err(|e| map_adapter_error("entity_batch_propose", e))?;
                if patches.is_empty() {
                    return Err(RuntimeError::InvalidParams(
                        "edits produced no changes".into(),
                    ));
                }
                reject_overlapping_patches(&patches)?;
                let patch_json = serde_json::to_string(&ProposalPayload::BytePatches {
                    patches,
                    schema_id: None,
                    entity_id: None,
                    fields: None,
                })
                .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                let prop = c
                    .writer
                    .propose(ProposalDraft {
                        id: proposal_id(&r.project_id, &r.request_id),
                        project_id: r.project_id,
                        request_id: r.request_id,
                        expected_revision: r.expected_revision,
                        patch_json,
                    })
                    .await?;
                to_json(&prop)
            }
        },
    )
}

fn collect_records<T: Serialize>(
    records: impl IntoIterator<Item = Result<T, RuntimeError>>,
) -> Result<Vec<T>, RuntimeError> {
    collect_within_budget(records, || {
        format!("records exceed {MAX_ENTITY_BATCH_RESPONSE_BYTES} bytes; ask for fewer at a time")
    })
}

/// Stops at the first item past the byte budget, before the rest are read.
fn collect_within_budget<T: Serialize>(
    items: impl IntoIterator<Item = Result<T, RuntimeError>>,
    too_big: impl Fn() -> String,
) -> Result<Vec<T>, RuntimeError> {
    let mut bytes = 0usize;
    let mut out = Vec::new();
    for item in items {
        let item = item?;
        let size = serde_json::to_vec(&item)
            .map_err(|e| RuntimeError::Internal(e.to_string()))?
            .len();
        bytes = bytes.saturating_add(size);
        if bytes > MAX_ENTITY_BATCH_RESPONSE_BYTES {
            return Err(RuntimeError::InvalidParams(too_big()));
        }
        out.push(item);
    }
    Ok(out)
}

/// Joins edits to one record so the adapter checks its fields together, keeping request order.
fn merge_edits(items: Vec<EntityEditItem>) -> Result<Vec<StagedEdit>, RuntimeError> {
    let mut edits: Vec<StagedEdit> = Vec::with_capacity(items.len());
    for item in items {
        require_non_empty(&item.schema_id, "edits.schema_id")?;
        require_non_empty(&item.entity_id, "edits.entity_id")?;
        if item.fields.is_empty() {
            return Err(RuntimeError::InvalidParams(
                "edit fields must be non-empty".into(),
            ));
        }
        let id = EntityId::from(item.entity_id);
        let Some(edit) = edits
            .iter_mut()
            .find(|e| e.schema_id == item.schema_id && e.id == id)
        else {
            edits.push(StagedEdit {
                schema_id: item.schema_id,
                id,
                changes: item.fields,
            });
            continue;
        };
        for (field, value) in item.fields {
            if edit.changes.contains_key(&field) {
                return Err(RuntimeError::InvalidParams(format!(
                    "edits set '{field}' twice on {} {}",
                    edit.schema_id, edit.id.0
                )));
            }
            edit.changes.insert(field, value);
        }
    }
    Ok(edits)
}

fn reject_overlapping_patches(patches: &[crate::sdk::BytePatch]) -> Result<(), RuntimeError> {
    let mut ranges = patches
        .iter()
        .map(|p| {
            let end = p
                .offset
                .checked_add(p.bytes.len())
                .ok_or_else(|| RuntimeError::InvalidParams("patch offset overflow".into()))?;
            Ok((p.offset, end))
        })
        .collect::<Result<Vec<_>, RuntimeError>>()?;
    ranges.sort_unstable();
    match ranges.windows(2).find(|w| w[1].0 < w[0].1) {
        Some(w) => Err(RuntimeError::InvalidParams(format!(
            "overlapping byte patches at 0x{:X}",
            w[1].0
        ))),
        None => Ok(()),
    }
}

type MatchedAdapter = (Arc<dyn GameAdapter>, String, Vec<CapabilityDescriptor>);

fn match_for_command(
    cmd: &str,
    platform: &dyn PlatformAdapter,
    catalog: &AdapterCatalog,
    rom: &[u8],
    base: BaseProvenance<'_>,
) -> Result<MatchedAdapter, RuntimeError> {
    let header = platform
        .probe_header(rom)
        .map_err(|e| RuntimeError::InvalidParams(e.to_string()))?;
    match catalog.match_rom(&header, rom, Some(base)) {
        CatalogMatch::Matched {
            adapter,
            profile_id,
            capabilities,
            ..
        } => Ok((adapter, profile_id, capabilities)),
        CatalogMatch::Downgraded { reason } => Err(RuntimeError::CapabilityDenied {
            command: cmd.to_owned(),
            missing: format!("entity_read ({reason})"),
        }),
    }
}

fn map_adapter_error(cmd: &str, err: AdapterError) -> RuntimeError {
    match err {
        AdapterError::DowngradedToLayer1(reason) => RuntimeError::CapabilityDenied {
            command: cmd.to_owned(),
            missing: format!("entity_read ({reason})"),
        },
        other => RuntimeError::InvalidParams(other.to_string()),
    }
}

fn require_non_empty(val: &str, field: &str) -> Result<(), RuntimeError> {
    if val.trim().is_empty() {
        return Err(RuntimeError::InvalidParams(format!(
            "{field} must be non-empty"
        )));
    }
    Ok(())
}

fn validate_rev(rev: Option<i64>) -> Result<(), RuntimeError> {
    if let Some(r) = rev {
        if r < 0 {
            return Err(RuntimeError::InvalidParams("rev must be >= 0".into()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
    use std::sync::Arc;

    use serde_json::json;

    use super::*;
    use crate::adapters::gba_platform::GbaPlatformAdapter;
    use crate::adapters::gen3_engine::tests::synthetic_emerald_fixture;
    use crate::adapters::gen3_engine::GBA_ROM_BASE_ADDR;
    use crate::persistence::store::ProjectStore;
    use crate::runtime::events::EventBus;
    use crate::runtime::project::register_project_commands_with_adapters;
    use crate::runtime::registry::{register_core_commands, CallerKind, CommandContext};
    use crate::runtime::writer::ProjectWriter;
    use crate::sdk::{FieldValue, StagedEdit};

    pub(super) struct TempDir(pub(super) PathBuf);

    impl TempDir {
        pub(super) fn new(label: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "cartridge-entities-{label}-{}-{id}",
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

    pub(super) fn build_runtime(
        dir: &Path,
        adapter: Arc<dyn GameAdapter>,
    ) -> (Arc<CommandRegistry>, CommandContext) {
        let store = ProjectStore::open(dir).expect("open store");
        let events = EventBus::default();
        let clock = Arc::new(AtomicI64::new(100));
        let writer = ProjectWriter::spawn_with_clock(
            store,
            events.clone(),
            Arc::new(move || clock.load(Ordering::SeqCst)),
        )
        .expect("spawn writer");
        let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
        let catalog = AdapterCatalog::new(vec![adapter]);
        let mut reg = CommandRegistry::new();
        register_core_commands(&mut reg).expect("register core");
        register_project_commands_with_adapters(&mut reg, Arc::clone(&platform), catalog.clone())
            .expect("register project");
        register_entity_commands(&mut reg, platform, catalog).expect("register entities");
        let ctx = CommandContext {
            caller: CallerKind::Ui,
            active_capabilities: BTreeSet::new(),
            writer,
            events,
        };
        (Arc::new(reg), ctx)
    }

    #[tokio::test]
    async fn entity_commands_capabilities_pagination_and_commit_round_trip() {
        let dir = TempDir::new("roundtrip");
        let (rom, adapter) = synthetic_emerald_fixture();
        let adapter = Arc::new(adapter);
        let (reg, ctx) = build_runtime(&dir.0, Arc::clone(&adapter) as Arc<dyn GameAdapter>);

        let rom_path = dir.0.join("synthetic.gba");
        fs::write(&rom_path, &rom).expect("write synthetic rom");
        reg.dispatch(
            "project_import",
            json!({"id": "p1", "rom_path": rom_path.to_string_lossy()}),
            &ctx,
        )
        .await
        .expect("import");

        // project_capabilities upgrades to EntityRead + EntityEdit.
        let caps: Vec<CapabilityDescriptor> = serde_json::from_value(
            reg.dispatch("project_capabilities", json!({"project_id": "p1"}), &ctx)
                .await
                .expect("caps"),
        )
        .expect("parse caps");
        assert!(caps
            .iter()
            .any(|c| c.kind == CapabilityKind::EntityRead && c.available));
        assert!(caps
            .iter()
            .any(|c| c.kind == CapabilityKind::EntityEdit && c.available));

        // entity_schemas exposes trainers schema.
        let schemas: EntitySchemasResponse = serde_json::from_value(
            reg.dispatch("entity_schemas", json!({"project_id": "p1"}), &ctx)
                .await
                .expect("schemas"),
        )
        .expect("parse schemas");
        assert_eq!(schemas.profile_id, "synthetic-emerald");
        assert_eq!(schemas.schemas.len(), 1);
        assert_eq!(schemas.schemas[0].id, "trainers");

        // entity_search paginates deterministically and rejects limit ceiling violations.
        let page1: EntitySearchResponse = serde_json::from_value(
            reg.dispatch(
                "entity_search",
                json!({"project_id": "p1", "schema_id": "trainers", "offset": 0, "limit": 2}),
                &ctx,
            )
            .await
            .expect("page 1"),
        )
        .expect("parse page 1");
        assert_eq!(page1.total, 3);
        assert_eq!(page1.items.len(), 2);
        assert!(page1.truncated);
        assert_eq!(page1.next_offset, Some(2));

        let page2: EntitySearchResponse = serde_json::from_value(
            reg.dispatch(
                "entity_search",
                json!({"project_id": "p1", "schema_id": "trainers", "offset": 2, "limit": 2}),
                &ctx,
            )
            .await
            .expect("page 2"),
        )
        .expect("parse page 2");
        assert_eq!(page2.items.len(), 1);
        assert_eq!(page2.items[0].label, "STEVEN");
        assert!(!page2.truncated);
        assert_eq!(page2.next_offset, None);

        let filtered: EntitySearchResponse = serde_json::from_value(
            reg.dispatch(
                "entity_search",
                json!({"project_id": "p1", "schema_id": "trainers", "query": "may"}),
                &ctx,
            )
            .await
            .expect("filtered"),
        )
        .expect("parse filtered");
        assert_eq!(filtered.total, 1);
        assert_eq!(filtered.items[0].id, EntityId::from("1"));

        for bad_limit in [0usize, MAX_ENTITY_SEARCH_LIMIT + 1] {
            let err = reg
                .dispatch(
                    "entity_search",
                    json!({"project_id": "p1", "schema_id": "trainers", "limit": bad_limit}),
                    &ctx,
                )
                .await
                .expect_err("bad limit must fail");
            assert_eq!(err.code(), "INVALID_PARAMS");
        }

        // entity_get reads trainer + party_ptr fields.
        let before: EntityGetResponse = serde_json::from_value(
            reg.dispatch(
                "entity_get",
                json!({"project_id": "p1", "schema_id": "trainers", "entity_id": "1"}),
                &ctx,
            )
            .await
            .expect("entity_get before"),
        )
        .expect("parse before");
        assert_eq!(before.rev, 0);
        assert_eq!(
            before.record.fields.get("party_0_lvl"),
            Some(&FieldValue::U8(15))
        );

        // Stage via apply_stage -> changes_propose -> changes_commit -> read-after-write via entity_get.
        let patches = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([
                        ("party_0_lvl".into(), FieldValue::U8(30)),
                        ("party_0_species".into(), FieldValue::U16(255)),
                    ]),
                },
            )
            .expect("apply_stage");
        reg.dispatch(
            "changes_propose",
            json!({
                "id": "prop-1",
                "project_id": "p1",
                "request_id": "req-1",
                "expected_revision": 0,
                "patches": patches
            }),
            &ctx,
        )
        .await
        .expect("propose");
        reg.dispatch(
            "changes_commit",
            json!({"project_id": "p1", "proposal_id": "prop-1"}),
            &ctx,
        )
        .await
        .expect("commit");

        // Rev 1 still matches via base_blob_sha256 provenance and reflects committed edits.
        let after: EntityGetResponse = serde_json::from_value(
            reg.dispatch(
                "entity_get",
                json!({"project_id": "p1", "schema_id": "trainers", "entity_id": "1"}),
                &ctx,
            )
            .await
            .expect("entity_get after"),
        )
        .expect("parse after");
        assert_eq!(after.rev, 1);
        assert_eq!(
            after.record.fields.get("party_0_lvl"),
            Some(&FieldValue::U8(30))
        );
        assert_eq!(
            after.record.fields.get("party_0_species"),
            Some(&FieldValue::U16(255))
        );
    }

    #[tokio::test]
    async fn downgraded_rom_stays_layer1_and_blocks_entity_commands() {
        let dir = TempDir::new("downgraded");
        let (mut rom, adapter) = synthetic_emerald_fixture();
        // Corrupt party_ptr outside ROM bounds (also changes base SHA-256).
        let t1 = 0x0400 + 40;
        rom[t1 + 36..t1 + 40].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x2000).to_le_bytes());

        let (reg, ctx) = build_runtime(&dir.0, Arc::new(adapter));
        let rom_path = dir.0.join("corrupted.gba");
        fs::write(&rom_path, &rom).expect("write corrupted rom");
        reg.dispatch(
            "project_import",
            json!({"id": "p-bad", "rom_path": rom_path.to_string_lossy()}),
            &ctx,
        )
        .await
        .expect("import");

        let caps: Vec<CapabilityDescriptor> = serde_json::from_value(
            reg.dispatch("project_capabilities", json!({"project_id": "p-bad"}), &ctx)
                .await
                .expect("caps"),
        )
        .expect("parse caps");
        let entity_read = caps
            .iter()
            .find(|c| c.kind == CapabilityKind::EntityRead)
            .expect("entity_read cap");
        assert!(!entity_read.available);
        assert!(entity_read.reason.is_some());

        let err = reg
            .dispatch("entity_schemas", json!({"project_id": "p-bad"}), &ctx)
            .await
            .expect_err("downgraded ROM must fail closed");
        assert_eq!(err.code(), "CAPABILITY_DENIED");

        let prop_err = reg
            .dispatch(
                "entity_propose",
                json!({
                    "project_id": "p-bad",
                    "request_id": "req-bad",
                    "expected_revision": 0,
                    "schema_id": "trainers",
                    "entity_id": "1",
                    "fields": { "party_0_lvl": { "kind": "u8", "value": 20 } }
                }),
                &ctx,
            )
            .await
            .expect_err("downgraded ROM must block entity_propose");
        assert_eq!(prop_err.code(), "CAPABILITY_DENIED");

        let names_err = reg
            .dispatch(
                "entity_names",
                json!({"project_id": "p-bad", "list": "trainer_classes"}),
                &ctx,
            )
            .await
            .expect_err("downgraded ROM must block entity_names");
        assert_eq!(names_err.code(), "CAPABILITY_DENIED");
    }

    #[tokio::test]
    async fn entity_propose_commits_round_trip_and_rejects_conflict_and_empty_fields() {
        let dir = TempDir::new("entity-propose");
        let (rom, adapter) = synthetic_emerald_fixture();
        let (reg, ctx) = build_runtime(&dir.0, Arc::new(adapter));
        let rom_path = dir.0.join("emerald.gba");
        fs::write(&rom_path, &rom).expect("write rom");
        reg.dispatch(
            "project_import",
            json!({"id": "p1", "rom_path": rom_path.to_string_lossy()}),
            &ctx,
        )
        .await
        .expect("import");

        let empty_err = reg
            .dispatch(
                "entity_propose",
                json!({
                    "project_id": "p1",
                    "request_id": "req-empty",
                    "expected_revision": 0,
                    "schema_id": "trainers",
                    "entity_id": "1",
                    "fields": {}
                }),
                &ctx,
            )
            .await
            .expect_err("empty fields rejected");
        assert_eq!(empty_err.code(), "INVALID_PARAMS");

        let conflict_err = reg
            .dispatch(
                "entity_propose",
                json!({
                    "project_id": "p1",
                    "request_id": "req-stale",
                    "expected_revision": 99,
                    "schema_id": "trainers",
                    "entity_id": "1",
                    "fields": { "party_0_lvl": { "kind": "u8", "value": 40 } }
                }),
                &ctx,
            )
            .await
            .expect_err("stale expected_revision rejected");
        assert_eq!(conflict_err.code(), "REVISION_CONFLICT");

        let prop = reg
            .dispatch(
                "entity_propose",
                json!({
                    "project_id": "p1",
                    "request_id": "req-ok",
                    "expected_revision": 0,
                    "schema_id": "trainers",
                    "entity_id": "1",
                    "fields": { "party_0_lvl": { "kind": "u8", "value": 40 } }
                }),
                &ctx,
            )
            .await
            .expect("entity_propose");
        let prop_id = prop["id"].as_str().expect("proposal id");
        let persisted: serde_json::Value =
            serde_json::from_str(prop["patch_json"].as_str().expect("patch_json")).expect("json");
        assert_eq!(persisted["schema_id"], "trainers");
        assert_eq!(persisted["entity_id"], "1");
        assert_eq!(
            persisted["fields"]["party_0_lvl"],
            json!({ "kind": "u8", "value": 40 })
        );
        reg.dispatch(
            "changes_commit",
            json!({ "project_id": "p1", "proposal_id": prop_id }),
            &ctx,
        )
        .await
        .expect("changes_commit");

        let after: EntityGetResponse = serde_json::from_value(
            reg.dispatch(
                "entity_get",
                json!({ "project_id": "p1", "schema_id": "trainers", "entity_id": "1" }),
                &ctx,
            )
            .await
            .expect("entity_get"),
        )
        .expect("parse after");
        assert_eq!(after.rev, 1);
        assert_eq!(
            after.record.fields.get("party_0_lvl"),
            Some(&FieldValue::U8(40))
        );
    }
}

#[cfg(test)]
#[path = "entities_batch_tests.rs"]
mod entities_batch_tests;
