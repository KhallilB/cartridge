use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::runtime::edit_reasons::{edited_names, listed_names, refuse};
use crate::runtime::map_look::register_map_command;
use crate::runtime::names::{name_list, RecordNames};
use crate::runtime::preview::register_preview_command;
use crate::runtime::project::layer1_capabilities;
use crate::runtime::registry::{
    add, parse, require_between, require_non_empty, require_not_negative, to_json, CommandRegistry,
    RiskLevel, RuntimeError,
};
use crate::runtime::staged_edits::{check_for_suggesting, read_for_suggesting};
use crate::runtime::writer::{proposal_id, ProjectWriter, ProposalDraft, ProposalPayload};
use crate::sdk::{
    AdapterError, BaseProvenance, BytePatch, CapabilityDescriptor, CapabilityKind, DerivedValue,
    EntityId, EntityRecord, EntitySchema, EntitySummary, FieldAvailability, FieldLimit,
    GameAdapter, MemberCapabilities, NameEntry, PlatformAdapter, ProfileMatch, RomHeader,
    UNKNOWN_GAME,
};

pub const DEFAULT_ENTITY_SEARCH_LIMIT: usize = 50;
pub const MAX_ENTITY_SEARCH_LIMIT: usize = 100;
pub const DEFAULT_ENTITY_NAMES_LIMIT: usize = 50;
pub const MAX_ENTITY_NAMES_LIMIT: usize = 200;
/// Matches the search page size, so one page of ids fits one batch.
pub const MAX_ENTITY_BATCH_IDS: usize = MAX_ENTITY_SEARCH_LIMIT;
pub const MAX_ENTITY_BATCH_EDITS: usize = 100;
pub const MAX_ENTITY_BATCH_RESPONSE_BYTES: usize = 1024 * 1024;
/// How an agent writes a value.
const VALUE_SHAPE: &str = r#"as entity_get returns it, such as {"kind":"u8","value":30}"#;

pub(super) const OVERLAPS: &str =
    "Two of these changes write to the same part of the game. Keep only one of them.";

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
        // An adapter that knows the game explains more than one that doesn't.
        let mut known_game: Option<String> = None;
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
                    if known_game.is_none() && reason != UNKNOWN_GAME {
                        known_game = Some(reason);
                    }
                }
            }
        }
        CatalogMatch::Downgraded {
            reason: known_game.unwrap_or_else(|| UNKNOWN_GAME.into()),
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
    /// Availability state for fields that aren't stored on this record.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub availability: BTreeMap<String, FieldAvailability>,
    /// Worked-out values derived from other fields or records.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub derived: Vec<DerivedValue>,
    /// Per-record member mutation overrides when dynamic ROM state restricts schema capabilities.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_capabilities: Option<MemberCapabilities>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityGetBatchResponse {
    pub project_id: String,
    pub rev: i64,
    pub records: Vec<EntityRecord>,
    /// In record order.
    pub names: Vec<BTreeMap<String, String>>,
    /// What the record list calls each one, in record order.
    pub labels: Vec<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityNamesResponse {
    pub project_id: String,
    pub rev: i64,
    pub list: String,
    pub names: Vec<NameEntry>,
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
    pub truncated: bool,
    pub next_offset: Option<usize>,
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
    query: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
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
    fields: BTreeMap<String, Value>,
    replaces: Option<String>,
}

/// Values stay unread, so `read_values` can name a bad one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EntityEditItem {
    pub(super) schema_id: String,
    pub(super) entity_id: String,
    pub(super) fields: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntityBatchProposeParams {
    project_id: String,
    request_id: String,
    expected_revision: i64,
    edits: Vec<EntityEditItem>,
    replaces: Option<String>,
}

fn scalar_field_value_variants() -> Vec<Value> {
    let tagged = |kind: &str, value: Value| {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["kind", "value"],
            "properties": {
                "kind": {"type": "string", "enum": [kind]},
                "value": value
            }
        })
    };
    let int_range = |min: i64, max: i64| json!({"type": "integer", "minimum": min, "maximum": max});
    vec![
        tagged("u8", int_range(0, i64::from(u8::MAX))),
        tagged("u16", int_range(0, i64::from(u16::MAX))),
        tagged("u32", int_range(0, i64::from(u32::MAX))),
        tagged("i8", int_range(i64::from(i8::MIN), i64::from(i8::MAX))),
        tagged("i16", int_range(i64::from(i16::MIN), i64::from(i16::MAX))),
        tagged("i32", int_range(i64::from(i32::MIN), i64::from(i32::MAX))),
        tagged("bool", json!({"type": "boolean"})),
        tagged("text", json!({"type": "string"})),
        tagged("pointer", int_range(0, i64::from(u32::MAX))),
        tagged("enum", json!({"type": "string"})),
        tagged(
            "bytes",
            json!({"type": "array", "items": int_range(0, i64::from(u8::MAX))}),
        ),
        tagged("entity_ref", json!({"type": "string"})),
        tagged(
            "scaled_int",
            json!({
                "type": "object",
                "additionalProperties": false,
                "minProperties": 1,
                "properties": {
                    "display": int_range(0, i64::from(u32::MAX)),
                    "raw": int_range(0, i64::from(u32::MAX))
                }
            }),
        ),
        tagged("bitset", int_range(0, i64::from(u32::MAX))),
    ]
}

fn field_value_schema() -> Value {
    let scalar = scalar_field_value_variants();
    let mut variants = scalar.clone();
    variants.push(json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["kind", "value"],
        "properties": {
            "kind": {"type": "string", "enum": ["list"]},
            "value": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["kind", "value"],
                    "anyOf": scalar
                }
            }
        }
    }));
    json!({
        "type": "object",
        "required": ["kind", "value"],
        "anyOf": variants
    })
}

/// Tells agents the shape of `fields`, since `kind` depends on the game's own schema.
pub(super) fn fields_schema(at_least: usize) -> Value {
    json!({
        "type": "object", "minProperties": at_least,
        "description": format!("Each value to change, by name. Send each value {VALUE_SHAPE}."),
        "additionalProperties": field_value_schema()
    })
}

fn replaces_schema() -> Value {
    json!({
        "type": "string", "minLength": 1,
        "description": "The id of a suggestion that is still waiting or has expired. This one takes its place, so the person sees only the newer one. Leave it out for a separate suggestion."
    })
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
        "List the kinds of record this game has (schema_id), and the values each kind holds.",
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
                let game =
                    read_matched_revision(&c.writer, &*platform, &catalog, &r.project_id, r.rev)
                        .await?;
                to_json(&EntitySchemasResponse {
                    project_id: r.project_id,
                    rev: game.rev,
                    profile_id: game.profile_id,
                    schemas: game.adapter.schemas_for_rom(&game.rom),
                })
            }
        },
    )?;

    let p_search = Arc::clone(&platform);
    let c_search = catalog.clone();
    add(
        reg,
        "entity_search",
        "Find records of one kind by name or number. Leave query out to list them all.",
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
                let mut r: EntitySearchParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                require_non_empty(&r.schema_id, "schema_id")?;
                validate_rev(r.rev)?;
                let limit = r.limit.unwrap_or(DEFAULT_ENTITY_SEARCH_LIMIT);
                require_between(limit, (1, MAX_ENTITY_SEARCH_LIMIT), "limit")?;
                let offset = r.offset.unwrap_or(0);
                let game =
                    read_matched_revision(&c.writer, &*platform, &catalog, &r.project_id, r.rev)
                        .await?;
                r.schema_id = game.adapter.canonical_schema_id(&r.schema_id).to_owned();
                let all = game
                    .adapter
                    .list_entities(&game.rom, &r.schema_id)
                    .map_err(|e| refuse(e, game.adapter.schemas(), &r.schema_id))?;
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
                    rev: game.rev,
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
        "Read one record: its values, the names behind its numbers, any limits or availability states, and worked-out values.",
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
                let mut r: EntityGetParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                require_non_empty(&r.schema_id, "schema_id")?;
                require_non_empty(&r.entity_id, "entity_id")?;
                validate_rev(r.rev)?;
                let game =
                    read_matched_revision(&c.writer, &*platform, &catalog, &r.project_id, r.rev)
                        .await?;
                r.schema_id = game.adapter.canonical_schema_id(&r.schema_id).to_owned();
                let view = game
                    .adapter
                    .view_entity_with_base(
                        &game.rom,
                        &r.schema_id,
                        &EntityId::from(r.entity_id),
                        Some(game.base()),
                    )
                    .map_err(|e| refuse(e, game.adapter.schemas(), &r.schema_id))?;
                let view = RecordNames::new(&*game.adapter, &game.rom).tell_apart(view);
                to_json(&EntityGetResponse {
                    project_id: r.project_id,
                    rev: game.rev,
                    record: view.record,
                    names: view.names,
                    limits: view.limits,
                    availability: view.availability,
                    derived: view.derived,
                    member_capabilities: view.member_capabilities,
                })
            }
        },
    )?;

    let (p_reads, c_reads) = (Arc::clone(&platform), catalog.clone());
    add(
        reg,
        "entity_get_batch",
        "Read several records of one kind at once.",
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
                let mut r: EntityGetBatchParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                require_non_empty(&r.schema_id, "schema_id")?;
                validate_rev(r.rev)?;
                if !(1..=MAX_ENTITY_BATCH_IDS).contains(&r.entity_ids.len()) {
                    return Err(RuntimeError::InvalidParams(format!(
                        "Ask for 1 to {MAX_ENTITY_BATCH_IDS} records at a time"
                    )));
                }
                let game =
                    read_matched_revision(&c.writer, &*platform, &catalog, &r.project_id, r.rev)
                        .await?;
                r.schema_id = game.adapter.canonical_schema_id(&r.schema_id).to_owned();
                let ids: Vec<_> = r.entity_ids.into_iter().map(EntityId::from).collect();
                let views = game.adapter.view_entities_with_base(
                    &game.rom,
                    &r.schema_id,
                    &ids,
                    Some(game.base()),
                );
                let schemas = game.adapter.schemas();
                let mut names = RecordNames::new(&*game.adapter, &game.rom);
                let named = collect_records(views.map(|view| {
                    view.map(|v| names.tell_apart(v))
                        .map(|v| (v.record, v.names))
                        .map_err(|e| refuse(e, schemas, &r.schema_id))
                }))?;
                let (records, names) = named.into_iter().unzip();
                let listed = listed_names(&*game.adapter, &game.rom, [&*r.schema_id]);
                let listed = listed.get(&r.schema_id);
                let labels = ids.iter().map(|id| listed?.get(id).cloned()).collect();
                to_json(&EntityGetBatchResponse {
                    project_id: r.project_id,
                    rev: game.rev,
                    records,
                    names,
                    labels,
                })
            }
        },
    )?;

    let (p_names, c_names) = (Arc::clone(&platform), catalog.clone());
    add(
        reg,
        "entity_names",
        "List or search the names behind a value's numbers. Use the list id that entity_schemas gives in display.names, and pass query to narrow long lists.",
        RiskLevel::ReadOnly,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "list"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "list": {"type": "string", "minLength": 1},
                "query": {"type": "string"},
                "offset": {"type": "integer", "minimum": 0},
                "limit": {"type": "integer", "minimum": 1, "maximum": MAX_ENTITY_NAMES_LIMIT},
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
                let paged = r.query.is_some() || r.offset.is_some() || r.limit.is_some();
                let requested_limit = if paged {
                    let limit = r.limit.unwrap_or(DEFAULT_ENTITY_NAMES_LIMIT);
                    require_between(limit, (1, MAX_ENTITY_NAMES_LIMIT), "limit")?;
                    Some(limit)
                } else {
                    None
                };
                let game = read_matched_revision(
                    &c.writer,
                    &*platform,
                    &catalog,
                    &r.project_id,
                    r.rev,
                )
                .await?;
                let all = name_list(&*game.adapter, &game.rom, &r.list)
                    .map_err(map_adapter_error)?;
                let (names, total, offset, limit, truncated, next_offset) =
                    if let Some(limit) = requested_limit {
                        let offset = r.offset.unwrap_or(0);
                        let needle = r
                            .query
                            .as_deref()
                            .map(str::trim)
                            .filter(|q| !q.is_empty())
                            .map(str::to_lowercase);
                        let mut total = 0usize;
                        let mut page = Vec::with_capacity(limit.min(all.len()));
                        let mut truncated = false;
                        for entry in all {
                            if let Some(ref q) = needle {
                                let matches = entry.name.to_lowercase().contains(q)
                                    || entry
                                        .detail
                                        .as_deref()
                                        .is_some_and(|d| d.to_lowercase().contains(q));
                                if !matches {
                                    continue;
                                }
                            }
                            if total >= offset {
                                if page.len() < limit {
                                    page.push(entry);
                                } else {
                                    truncated = true;
                                }
                            }
                            total = total.saturating_add(1);
                        }
                        let names = collect_within_budget(page.into_iter().map(Ok), || {
                            format!("name list exceeds {MAX_ENTITY_BATCH_RESPONSE_BYTES} bytes")
                        })?;
                        let next_offset = if truncated {
                            offset.checked_add(names.len())
                        } else {
                            None
                        };
                        (names, total, offset, limit, truncated, next_offset)
                    } else {
                        let names = collect_within_budget(all.into_iter().map(Ok), || {
                            format!("name list exceeds {MAX_ENTITY_BATCH_RESPONSE_BYTES} bytes")
                        })?;
                        let total = names.len();
                        (names, total, 0, total, false, None)
                    };
                to_json(&EntityNamesResponse {
                    project_id: r.project_id,
                    rev: game.rev,
                    list: r.list,
                    names,
                    total,
                    offset,
                    limit,
                    truncated,
                    next_offset,
                })
            }
        },
    )?;

    register_preview_command(reg, Arc::clone(&platform), catalog.clone())?;
    register_map_command(reg, Arc::clone(&platform), catalog.clone())?;

    let (p_batch, c_batch) = (Arc::clone(&platform), catalog.clone());
    add(
        reg,
        "entity_propose",
        "Suggest new values for one record, after checking them with change_preview. The suggestion waits for the person to approve it in Cartridge; proposal_get says what they decided.",
        RiskLevel::StageProposal,
        json!({
            "type": "object", "additionalProperties": false,
            "required": ["project_id", "request_id", "expected_revision", "schema_id", "entity_id", "fields"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1}, "request_id": {"type": "string", "minLength": 1},
                "expected_revision": {"type": "integer", "minimum": 0}, "schema_id": {"type": "string", "minLength": 1},
                "entity_id": {"type": "string", "minLength": 1}, "fields": fields_schema(1),
                "replaces": replaces_schema()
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
                r.replaces.iter().try_for_each(|id| require_non_empty(id, "replaces"))?;
                validate_rev(Some(r.expected_revision))?;
                if r.fields.is_empty() {
                    return Err(RuntimeError::InvalidParams(
                        "fields can't be empty".into(),
                    ));
                }
                let version = (&*r.project_id, &*r.request_id, r.expected_revision);
                let game =
                    read_for_suggesting(&c.writer, &*platform, &catalog, version).await?;
                let asked = vec![EntityEditItem {
                    schema_id: r.schema_id,
                    entity_id: r.entity_id,
                    fields: r.fields,
                }];
                let asked = settle_kinds(&*game.adapter, asked)?;
                let (edits, patches) =
                    check_for_suggesting(&game, &*platform, &catalog, &asked, |_, why| why)?;
                let edit = edits.into_iter().next();
                let edit = edit.map(|e| (e.schema_id, e.id.0, e.changes));
                let (schema_id, entity_id, fields) = edit.unwrap_or_default();
                let patch_json = serde_json::to_string(&ProposalPayload::BytePatches {
                    patches,
                    schema_id: Some(schema_id),
                    entity_id: Some(entity_id),
                    fields: Some(fields),
                    edits: None,
                    what_changes: None,
                    parts: None,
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
                        replaces: r.replaces,
                    })
                    .await?;
                to_json(&prop)
            }
        },
    )?;

    add(
        reg,
        "entity_batch_propose",
        "Suggest changes to several records as one suggestion, after checking them with change_preview. It waits for the person to approve all of it in Cartridge; proposal_get says what they decided.",
        RiskLevel::StageProposal,
        json!({
            "type": "object", "additionalProperties": false,
            "required": ["project_id", "request_id", "expected_revision", "edits"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1}, "request_id": {"type": "string", "minLength": 1},
                "expected_revision": {"type": "integer", "minimum": 0},
                "edits": {"type": "array", "minItems": 1, "maxItems": MAX_ENTITY_BATCH_EDITS, "items": {"type": "object", "additionalProperties": false, "required": ["schema_id", "entity_id", "fields"], "properties": {"schema_id": {"type": "string", "minLength": 1}, "entity_id": {"type": "string", "minLength": 1}, "fields": fields_schema(1)}}},
                "replaces": replaces_schema()
            }
        }),
        move |p, c| {
            let (platform, catalog) = (Arc::clone(&p_batch), c_batch.clone());
            async move {
                let r: EntityBatchProposeParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                require_non_empty(&r.request_id, "request_id")?;
                r.replaces.iter().try_for_each(|id| require_non_empty(id, "replaces"))?;
                validate_rev(Some(r.expected_revision))?;
                let asked = merge_edits(r.edits, false)?;
                let version = (&*r.project_id, &*r.request_id, r.expected_revision);
                let game =
                    read_for_suggesting(&c.writer, &*platform, &catalog, version).await?;
                let asked = settle_kinds(&*game.adapter, asked)?;
                let (edits, patches) =
                    check_for_suggesting(&game, &*platform, &catalog, &asked, |nth, why| {
                        let names = edited_names(&*game.adapter, &game.rom, &asked);
                        let name = names.get(nth).map_or("", |name| name);
                        format!("{name}: {why}")
                    })?;
                let patch_json = serde_json::to_string(&ProposalPayload::BytePatches {
                    patches,
                    schema_id: None,
                    entity_id: None,
                    fields: None,
                    edits: Some(edits),
                    what_changes: None,
                    parts: None,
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
                        replaces: r.replaces,
                    })
                    .await?;
                to_json(&prop)
            }
        },
    )
}

pub(super) fn collect_records<T: Serialize>(
    records: impl IntoIterator<Item = Result<T, RuntimeError>>,
) -> Result<Vec<T>, RuntimeError> {
    collect_within_budget(records, || {
        format!("records exceed {MAX_ENTITY_BATCH_RESPONSE_BYTES} bytes; ask for fewer at a time")
    })
}

/// Stops at the first item past the byte budget.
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
/// `allow_empty` accepts a record with no changes.
pub(super) fn merge_edits(
    items: Vec<EntityEditItem>,
    allow_empty: bool,
) -> Result<Vec<EntityEditItem>, RuntimeError> {
    if !(1..=MAX_ENTITY_BATCH_EDITS).contains(&items.len()) {
        return Err(RuntimeError::InvalidParams(format!(
            "Send 1 to {MAX_ENTITY_BATCH_EDITS} edits at a time"
        )));
    }
    let mut edits: Vec<EntityEditItem> = Vec::with_capacity(items.len());
    for item in items {
        require_non_empty(&item.schema_id, "edits.schema_id")?;
        require_non_empty(&item.entity_id, "edits.entity_id")?;
        if item.fields.is_empty() && !allow_empty {
            return Err(RuntimeError::InvalidParams(
                "edits.fields can't be empty".into(),
            ));
        }
        let Some(edit) = edits
            .iter_mut()
            .find(|e| e.schema_id == item.schema_id && e.entity_id == item.entity_id)
        else {
            edits.push(item);
            continue;
        };
        for (field, value) in item.fields {
            if edit.fields.contains_key(&field) {
                return Err(RuntimeError::InvalidParams(format!(
                    "edits set '{field}' twice on {} {}",
                    edit.schema_id, edit.entity_id
                )));
            }
            edit.fields.insert(field, value);
        }
    }
    Ok(edits)
}

/// Names each kind as the game saves it, so two names for one record can't be set apart.
pub(super) fn settle_kinds(
    adapter: &dyn GameAdapter,
    mut edits: Vec<EntityEditItem>,
) -> Result<Vec<EntityEditItem>, RuntimeError> {
    for edit in &mut edits {
        edit.schema_id = adapter.canonical_schema_id(&edit.schema_id).to_owned();
    }
    merge_edits(edits, true)
}

/// The kind a request names, as the project's game saves it. Unchanged if the game isn't known.
pub(super) async fn settle_kind(
    writer: &ProjectWriter,
    (platform, catalog): (&dyn PlatformAdapter, &AdapterCatalog),
    project_id: &str,
    schema_id: String,
) -> String {
    let mut adapters = catalog.adapters.iter();
    // Only a second name is worth reading the game for.
    if adapters.all(|adapter| adapter.canonical_schema_id(&schema_id) == schema_id) {
        return schema_id;
    }
    match read_matched_revision(writer, platform, catalog, project_id, None).await {
        Ok(game) => game.adapter.canonical_schema_id(&schema_id).to_owned(),
        Err(_) => schema_id,
    }
}

pub(super) fn reject_overlapping_patches(patches: &[BytePatch]) -> Result<(), RuntimeError> {
    let mut ranges = patches
        .iter()
        .map(|p| {
            let end = p.offset.checked_add(p.bytes.len()).ok_or_else(|| {
                RuntimeError::InvalidParams("This goes past the end of the game file".into())
            })?;
            Ok((p.offset, end))
        })
        .collect::<Result<Vec<_>, RuntimeError>>()?;
    ranges.sort_unstable();
    match ranges.windows(2).find(|w| w[1].0 < w[0].1) {
        Some(_) => Err(RuntimeError::EditRefused(OVERLAPS.into())),
        None => Ok(()),
    }
}

/// One version of a project's game, with the adapter that reads it.
pub(super) struct MatchedRevision {
    pub(super) rev: i64,
    pub(super) rom: Vec<u8>,
    /// `None` when this version is the original itself.
    pub(super) base_rom: Option<Vec<u8>>,
    pub(super) base_sha256: String,
    pub(super) adapter: Arc<dyn GameAdapter>,
    pub(super) profile_id: String,
    pub(super) capabilities: Vec<CapabilityDescriptor>,
}

impl MatchedRevision {
    pub(super) fn base(&self) -> BaseProvenance<'_> {
        BaseProvenance {
            sha256: &self.base_sha256,
            rom: self.base_rom.as_deref().unwrap_or(&self.rom),
        }
    }
}

pub(super) async fn read_matched_revision(
    writer: &ProjectWriter,
    platform: &dyn PlatformAdapter,
    catalog: &AdapterCatalog,
    project_id: &str,
    rev: Option<i64>,
) -> Result<MatchedRevision, RuntimeError> {
    let (project, rev, rom, base_rom) = writer.read_project_revision(project_id, rev).await?;
    let base = BaseProvenance {
        sha256: &project.base_blob_sha256,
        rom: base_rom.as_deref().unwrap_or(&rom),
    };
    let (adapter, profile_id, capabilities) = match_adapter(platform, catalog, &rom, base)?;
    Ok(MatchedRevision {
        rev,
        rom,
        base_rom,
        base_sha256: project.base_blob_sha256,
        adapter,
        profile_id,
        capabilities,
    })
}

/// Why this game's records can't be edited, or `None` when they can.
pub(super) fn why_not_editable(capabilities: &[CapabilityDescriptor]) -> Option<&str> {
    let edit = capabilities
        .iter()
        .find(|c| c.kind == CapabilityKind::EntityEdit);
    if edit.is_some_and(|c| c.available) {
        return None;
    }
    Some(
        edit.and_then(|c| c.reason.as_deref())
            .unwrap_or("no reason was given"),
    )
}

type MatchedAdapter = (Arc<dyn GameAdapter>, String, Vec<CapabilityDescriptor>);

pub(super) fn match_adapter(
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
        CatalogMatch::Downgraded { reason } if is_known(platform, catalog, base) => {
            Err(RuntimeError::RecordsLost(reason))
        }
        CatalogMatch::Downgraded { reason } => Err(RuntimeError::GameLacks(reason)),
    }
}

/// True when the game a project started from has records.
fn is_known(
    platform: &dyn PlatformAdapter,
    catalog: &AdapterCatalog,
    base: BaseProvenance<'_>,
) -> bool {
    let header = platform.probe_header(base.rom);
    header.is_ok_and(|header| {
        let found = catalog.match_rom(&header, base.rom, Some(base));
        matches!(found, CatalogMatch::Matched { .. })
    })
}

pub(super) fn map_adapter_error(err: AdapterError) -> RuntimeError {
    match err {
        AdapterError::DowngradedToLayer1(reason) => RuntimeError::GameLacks(reason),
        other => RuntimeError::InvalidParams(other.to_string()),
    }
}

pub(super) fn validate_rev(rev: Option<i64>) -> Result<(), RuntimeError> {
    rev.map_or(Ok(()), |rev| require_not_negative(rev, "rev"))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeSet;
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
    use crate::runtime::registry::{
        register_core_commands_with_adapters, CallerKind, CommandContext,
    };
    use crate::runtime::writer::ProjectWriter;
    use crate::sdk::FieldValue;

    pub(crate) struct TempDir(pub(crate) PathBuf);

    impl TempDir {
        pub(crate) fn new(label: &str) -> Self {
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

    pub(crate) fn build_runtime(
        dir: &Path,
        adapter: Arc<dyn GameAdapter>,
    ) -> (Arc<CommandRegistry>, CommandContext) {
        let store = ProjectStore::open_unchecked(dir).expect("open store");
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
        register_core_commands_with_adapters(&mut reg, Arc::clone(&platform), catalog.clone())
            .expect("register core");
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

        // Stage via entity_propose -> changes_commit -> read-after-write via entity_get.
        let staged = reg
            .dispatch(
                "entity_propose",
                json!({
                    "project_id": "p1", "request_id": "req-1", "expected_revision": 0,
                    "schema_id": "trainers", "entity_id": "1",
                    "fields": {
                        "party_0_lvl": FieldValue::U8(30), "party_0_species": FieldValue::U16(255)
                    }
                }),
                &ctx,
            )
            .await
            .expect("propose");
        reg.dispatch(
            "changes_commit",
            json!({"project_id": "p1", "proposal_id": staged["id"]}),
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

    struct NamesFixtureAdapter {
        schemas: Vec<EntitySchema>,
        entries: Vec<NameEntry>,
    }

    impl NamesFixtureAdapter {
        fn new() -> Self {
            use crate::sdk::{FieldConstraints, FieldDescriptor, FieldDisplay, FieldType};

            let mut entries = vec![
                NameEntry {
                    value: 0,
                    name: "Iron Blade".into(),
                    detail: Some("Light · 40".into()),
                },
                NameEntry {
                    value: 1,
                    name: "Frost Lance".into(),
                    detail: Some("Heavy · 90".into()),
                },
                NameEntry {
                    value: 2,
                    name: "Storm Hammer".into(),
                    detail: Some("Heavy · 110".into()),
                },
                NameEntry {
                    value: 3,
                    name: "Amber Staff".into(),
                    detail: Some("Arcane · 65".into()),
                },
                NameEntry {
                    value: 4,
                    name: "Éclair Staff".into(),
                    detail: Some("Über · 75".into()),
                },
            ];
            for idx in 5..210u32 {
                entries.push(NameEntry {
                    value: idx,
                    name: format!("Gear {idx}"),
                    detail: Some(format!("Tier {}", idx % 5)),
                });
            }
            Self {
                schemas: vec![EntitySchema {
                    id: "items".into(),
                    label: "Items".into(),
                    fields: vec![FieldDescriptor {
                        name: "tier".into(),
                        label: "Tier".into(),
                        field_type: FieldType::U8,
                        constraints: FieldConstraints::default(),
                        display: FieldDisplay::default(),
                    }],
                    operations: Vec::new(),
                    creation_template: None,
                    members: None,
                }],
                entries,
            }
        }
    }

    impl GameAdapter for NamesFixtureAdapter {
        fn match_rom(&self, _header: &RomHeader, _rom: &[u8]) -> ProfileMatch {
            ProfileMatch::Matched {
                profile_id: "names-fixture".into(),
                title: "Names Fixture".into(),
                capabilities: vec![CapabilityDescriptor {
                    kind: CapabilityKind::EntityRead,
                    available: true,
                    reason: None,
                }],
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
            if schema_id == "items" {
                Ok(vec![EntitySummary {
                    id: "0".into(),
                    label: "Iron Blade".into(),
                }])
            } else {
                Err(AdapterError::UnknownSchema(schema_id.into()))
            }
        }

        fn read_entity(
            &self,
            _rom: &[u8],
            schema_id: &str,
            id: &EntityId,
        ) -> Result<EntityRecord, AdapterError> {
            if schema_id == "items" && id.as_str() == "0" {
                Ok(EntityRecord {
                    schema_id: "items".into(),
                    id: "0".into(),
                    fields: BTreeMap::from([("tier".into(), FieldValue::U8(1))]),
                })
            } else {
                Err(AdapterError::UnknownEntity {
                    schema_id: schema_id.into(),
                    id: id.clone(),
                })
            }
        }

        fn stage_edit(
            &self,
            _rom: &[u8],
            edit: &crate::sdk::StagedEdit,
        ) -> Result<Vec<BytePatch>, AdapterError> {
            Err(AdapterError::UnknownSchema(edit.schema_id.clone()))
        }

        fn name_list(&self, _rom: &[u8], list: &str) -> Result<Vec<NameEntry>, AdapterError> {
            if list == "gear" {
                Ok(self.entries.clone())
            } else {
                Err(AdapterError::UnknownNameList(list.into()))
            }
        }
    }

    #[tokio::test]
    async fn entity_get_omits_empty_availability_and_derived_keys() {
        let dir = TempDir::new("get-omits-empty");
        let rom = crate::homebrew_fixture::build_homebrew_rom();
        let (reg, ctx) = build_runtime(&dir.0, Arc::new(NamesFixtureAdapter::new()));
        ctx.writer
            .create_project("p1", "Names", &rom)
            .await
            .expect("create project");

        let raw = reg
            .dispatch(
                "entity_get",
                json!({"project_id": "p1", "schema_id": "items", "entity_id": "0"}),
                &ctx,
            )
            .await
            .expect("entity_get");
        let obj = raw.as_object().expect("entity_get JSON object");
        assert!(
            !obj.contains_key("availability"),
            "empty availability must be omitted from JSON: {raw}"
        );
        assert!(
            !obj.contains_key("derived"),
            "empty derived must be omitted from JSON: {raw}"
        );
        let parsed: EntityGetResponse = serde_json::from_value(raw).expect("parse entity_get");
        assert!(parsed.availability.is_empty());
        assert!(parsed.derived.is_empty());
    }

    #[tokio::test]
    async fn entity_get_and_change_preview_return_identical_availability_and_derived() {
        use crate::adapters::gen3::derived::tests::derived_practice_fixture;
        use crate::sdk::{FieldAvailability, RecordView};

        let dir = TempDir::new("get-preview-parity");
        let (rom, adapter) = derived_practice_fixture();
        let (reg, ui_ctx) = build_runtime(&dir.0, Arc::new(adapter));
        ui_ctx
            .writer
            .create_project("p1", "Derived Practice", &rom)
            .await
            .expect("create project");

        let embedded_ctx = CommandContext {
            caller: CallerKind::EmbeddedAgent {
                provider: "anthropic".into(),
            },
            ..ui_ctx.clone()
        };
        let mcp_ctx = CommandContext {
            caller: CallerKind::McpAgent {
                client_id: "test-client".into(),
            },
            ..ui_ctx.clone()
        };

        for (label, ctx) in [
            ("ui", &ui_ctx),
            ("embedded", &embedded_ctx),
            ("mcp", &mcp_ctx),
        ] {
            let get_val = reg
                .dispatch(
                    "entity_get",
                    json!({"project_id": "p1", "schema_id": "trainers", "entity_id": "1"}),
                    ctx,
                )
                .await
                .expect("entity_get");
            let got: EntityGetResponse = serde_json::from_value(get_val).expect("parse entity_get");

            let preview_val = reg
                .dispatch(
                    "change_preview",
                    json!({
                        "project_id": "p1",
                        "edits": [{"schema_id": "trainers", "entity_id": "1", "fields": {}}]
                    }),
                    ctx,
                )
                .await
                .expect("change_preview");
            let before: RecordView =
                serde_json::from_value(preview_val["records"][0]["before"].clone())
                    .expect("parse preview before");

            assert!(
                !got.availability.is_empty(),
                "{label}: missing availability"
            );
            assert!(!got.derived.is_empty(), "{label}: missing derived");
            assert!(
                got.availability
                    .values()
                    .any(|a| matches!(a, FieldAvailability::CanBeStored { .. })),
                "{label}: expected CanBeStored"
            );
            assert!(
                got.availability
                    .values()
                    .any(|a| matches!(a, FieldAvailability::NotStored { .. })),
                "{label}: expected NotStored"
            );
            assert_eq!(
                got.availability, before.availability,
                "{label} availability"
            );
            assert_eq!(got.derived, before.derived, "{label} derived");
        }
    }

    #[tokio::test]
    async fn entity_names_omitting_params_returns_full_list_with_details() {
        let dir = TempDir::new("names-full");
        let rom = crate::homebrew_fixture::build_homebrew_rom();
        let (reg, ctx) = build_runtime(&dir.0, Arc::new(NamesFixtureAdapter::new()));
        ctx.writer
            .create_project("p1", "Names", &rom)
            .await
            .expect("create project");

        let resp: EntityNamesResponse = serde_json::from_value(
            reg.dispatch(
                "entity_names",
                json!({"project_id": "p1", "list": "gear"}),
                &ctx,
            )
            .await
            .expect("entity_names"),
        )
        .expect("parse entity_names");

        assert_eq!(resp.names.len(), 210);
        assert_eq!(resp.total, 210);
        assert_eq!(resp.offset, 0);
        assert_eq!(resp.limit, 210);
        assert!(!resp.truncated);
        assert_eq!(resp.next_offset, None);
        assert_eq!(resp.names[1].name, "Frost Lance");
        assert_eq!(resp.names[1].detail.as_deref(), Some("Heavy · 90"));
    }

    #[tokio::test]
    async fn entity_names_filters_by_query_against_name_and_detail_and_paginates() {
        let dir = TempDir::new("names-filter");
        let rom = crate::homebrew_fixture::build_homebrew_rom();
        let (reg, ctx) = build_runtime(&dir.0, Arc::new(NamesFixtureAdapter::new()));
        ctx.writer
            .create_project("p1", "Names", &rom)
            .await
            .expect("create project");

        // Substring match against name (case-insensitive).
        let by_name: EntityNamesResponse = serde_json::from_value(
            reg.dispatch(
                "entity_names",
                json!({"project_id": "p1", "list": "gear", "query": "LANCE"}),
                &ctx,
            )
            .await
            .expect("by name"),
        )
        .expect("parse by name");
        assert_eq!(by_name.total, 1);
        assert_eq!(by_name.offset, 0);
        assert_eq!(by_name.limit, DEFAULT_ENTITY_NAMES_LIMIT);
        assert!(!by_name.truncated);
        assert_eq!(by_name.next_offset, None);
        assert_eq!(by_name.names[0].name, "Frost Lance");
        assert_eq!(by_name.names[0].detail.as_deref(), Some("Heavy · 90"));

        // Trimmed whitespace query and Unicode case folding against name and detail.
        let trimmed: EntityNamesResponse = serde_json::from_value(
            reg.dispatch(
                "entity_names",
                json!({"project_id": "p1", "list": "gear", "query": "  heavy  "}),
                &ctx,
            )
            .await
            .expect("trimmed"),
        )
        .expect("parse trimmed");
        assert_eq!(trimmed.total, 2);

        for unicode_q in ["éclair", "ÉCLAIR", "über", "ÜBER"] {
            let folded: EntityNamesResponse = serde_json::from_value(
                reg.dispatch(
                    "entity_names",
                    json!({"project_id": "p1", "list": "gear", "query": unicode_q}),
                    &ctx,
                )
                .await
                .expect("unicode query"),
            )
            .expect("parse unicode query");
            assert_eq!(folded.total, 1, "query {unicode_q}");
            assert_eq!(folded.names[0].name, "Éclair Staff", "query {unicode_q}");
        }

        // Whitespace-only query falls back to matching all entries with DEFAULT_ENTITY_NAMES_LIMIT.
        let blank: EntityNamesResponse = serde_json::from_value(
            reg.dispatch(
                "entity_names",
                json!({"project_id": "p1", "list": "gear", "query": "   "}),
                &ctx,
            )
            .await
            .expect("blank query"),
        )
        .expect("parse blank query");
        assert_eq!(blank.total, 210);
        assert_eq!(blank.limit, DEFAULT_ENTITY_NAMES_LIMIT);
        assert_eq!(blank.names.len(), DEFAULT_ENTITY_NAMES_LIMIT);
        assert!(blank.truncated);
        assert_eq!(blank.next_offset, Some(DEFAULT_ENTITY_NAMES_LIMIT));

        // Substring match against detail (case-insensitive) + pagination.
        let page1: EntityNamesResponse = serde_json::from_value(
            reg.dispatch(
                "entity_names",
                json!({"project_id": "p1", "list": "gear", "query": "heavy", "offset": 0, "limit": 1}),
                &ctx,
            )
            .await
            .expect("page 1"),
        )
        .expect("parse page 1");
        assert_eq!(page1.total, 2);
        assert_eq!(page1.offset, 0);
        assert_eq!(page1.limit, 1);
        assert!(page1.truncated);
        assert_eq!(page1.next_offset, Some(1));
        assert_eq!(page1.names.len(), 1);
        assert_eq!(page1.names[0].name, "Frost Lance");

        let page2: EntityNamesResponse = serde_json::from_value(
            reg.dispatch(
                "entity_names",
                json!({"project_id": "p1", "list": "gear", "query": "heavy", "offset": 1, "limit": 1}),
                &ctx,
            )
            .await
            .expect("page 2"),
        )
        .expect("parse page 2");
        assert_eq!(page2.total, 2);
        assert_eq!(page2.offset, 1);
        assert_eq!(page2.limit, 1);
        assert!(!page2.truncated);
        assert_eq!(page2.next_offset, None);
        assert_eq!(page2.names.len(), 1);
        assert_eq!(page2.names[0].name, "Storm Hammer");

        // Providing offset alone uses DEFAULT_ENTITY_NAMES_LIMIT (50).
        let default_page: EntityNamesResponse = serde_json::from_value(
            reg.dispatch(
                "entity_names",
                json!({"project_id": "p1", "list": "gear", "offset": 0}),
                &ctx,
            )
            .await
            .expect("default page"),
        )
        .expect("parse default page");
        assert_eq!(default_page.total, 210);
        assert_eq!(default_page.limit, DEFAULT_ENTITY_NAMES_LIMIT);
        assert_eq!(default_page.names.len(), DEFAULT_ENTITY_NAMES_LIMIT);
        assert!(default_page.truncated);
        assert_eq!(default_page.next_offset, Some(DEFAULT_ENTITY_NAMES_LIMIT));

        // Exact boundary limit == MAX_ENTITY_NAMES_LIMIT (200) succeeds.
        let max_page: EntityNamesResponse = serde_json::from_value(
            reg.dispatch(
                "entity_names",
                json!({"project_id": "p1", "list": "gear", "limit": MAX_ENTITY_NAMES_LIMIT}),
                &ctx,
            )
            .await
            .expect("max limit page"),
        )
        .expect("parse max limit page");
        assert_eq!(max_page.total, 210);
        assert_eq!(max_page.limit, MAX_ENTITY_NAMES_LIMIT);
        assert_eq!(max_page.names.len(), MAX_ENTITY_NAMES_LIMIT);
        assert!(max_page.truncated);
        assert_eq!(max_page.next_offset, Some(MAX_ENTITY_NAMES_LIMIT));

        // Exact offset == total and offset > total return empty slices cleanly without panicking.
        for offset in [210usize, 999] {
            let past_end: EntityNamesResponse = serde_json::from_value(
                reg.dispatch(
                    "entity_names",
                    json!({"project_id": "p1", "list": "gear", "offset": offset, "limit": 10}),
                    &ctx,
                )
                .await
                .expect("past end"),
            )
            .expect("parse past end");
            assert_eq!(past_end.total, 210, "offset {offset}");
            assert_eq!(past_end.offset, offset);
            assert_eq!(past_end.limit, 10);
            assert!(past_end.names.is_empty(), "offset {offset}");
            assert!(!past_end.truncated, "offset {offset}");
            assert_eq!(past_end.next_offset, None, "offset {offset}");
        }
    }

    #[tokio::test]
    async fn entity_names_rejects_zero_or_over_max_limit_and_unknown_params() {
        let dir = TempDir::new("names-invalid");
        let rom = crate::homebrew_fixture::build_homebrew_rom();
        let (reg, ctx) = build_runtime(&dir.0, Arc::new(NamesFixtureAdapter::new()));
        ctx.writer
            .create_project("p1", "Names", &rom)
            .await
            .expect("create project");

        for bad_limit in [0usize, MAX_ENTITY_NAMES_LIMIT + 1] {
            let err = reg
                .dispatch(
                    "entity_names",
                    json!({"project_id": "p1", "list": "gear", "limit": bad_limit}),
                    &ctx,
                )
                .await
                .expect_err("bad limit must fail");
            assert_eq!(err.code(), "INVALID_PARAMS");
            assert_eq!(
                err.to_string(),
                format!("limit must be 1 to {MAX_ENTITY_NAMES_LIMIT}")
            );
        }

        let err = reg
            .dispatch(
                "entity_names",
                json!({"project_id": "p1", "list": "gear", "unknown_flag": true}),
                &ctx,
            )
            .await
            .expect_err("unknown param must fail");
        assert_eq!(err.code(), "INVALID_PARAMS");
        assert!(err.to_string().contains("unknown_flag"));
    }

    #[tokio::test]
    async fn repoint_commit_supports_undo_checkpoints_bps_export_and_older_revisions() {
        use crate::adapters::gen3::upgrades::tests::{default_free_space, upgrade_fixture};
        use crate::persistence::patch::apply_to_source;
        use crate::runtime::patch::register_patch_commands;
        use crate::runtime::project::ProjectSnapshot;
        use crate::sdk::CapabilityKind;

        let dir = TempDir::new("repoint-lifecycle");
        let (base_rom, base_sha, adapter) = upgrade_fixture(default_free_space());
        let adapter: Arc<dyn GameAdapter> = Arc::new(adapter);

        let store = ProjectStore::open_unchecked(&dir.0).expect("open store");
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
        register_core_commands_with_adapters(&mut reg, Arc::clone(&platform), catalog.clone())
            .expect("register core");
        register_project_commands_with_adapters(&mut reg, Arc::clone(&platform), catalog.clone())
            .expect("register project");
        register_entity_commands(&mut reg, Arc::clone(&platform), catalog.clone())
            .expect("register entities");
        let patch_root = dir.0.join("patches");
        register_patch_commands(&mut reg, platform, catalog, patch_root.clone())
            .expect("register patch");
        let ctx = CommandContext {
            caller: CallerKind::Ui,
            active_capabilities: BTreeSet::new(),
            writer,
            events,
        };

        let rom_path = dir.0.join("upgrade.gba");
        fs::write(&rom_path, &base_rom).expect("write rom");
        reg.dispatch(
            "project_import",
            json!({"id": "p1", "rom_path": rom_path.to_string_lossy()}),
            &ctx,
        )
        .await
        .expect("import");

        // Record rev-0 pointer before repointing.
        let before_get = reg
            .dispatch(
                "entity_get",
                json!({"project_id": "p1", "schema_id": "trainers", "entity_id": "1"}),
                &ctx,
            )
            .await
            .expect("rev-0 entity_get");
        let orig_ptr = before_get["record"]["fields"]["party_ptr"]["value"]
            .as_u64()
            .expect("orig party_ptr");
        assert_eq!(
            before_get["record"]["fields"]["party_flags"]["value"],
            json!(0)
        );

        // Save a pending pre-move proposal at rev 0 so we verify it stays readable after repointing.
        let pre_move_prop = reg
            .dispatch(
                "entity_propose",
                json!({
                    "project_id": "p1",
                    "request_id": "pre-move-lvl",
                    "expected_revision": 0,
                    "schema_id": "trainers",
                    "entity_id": "1",
                    "fields": {"party_0_lvl": {"kind": "u8", "value": 33}}
                }),
                &ctx,
            )
            .await
            .expect("pre-move propose");
        let pre_move_id = pre_move_prop["id"]
            .as_str()
            .expect("pre-move id")
            .to_owned();

        // Propose and commit a repointing layout upgrade (party_has_moves = true) -> rev 1.
        let repoint_prop = reg
            .dispatch(
                "entity_propose",
                json!({
                    "project_id": "p1",
                    "request_id": "repoint-moves",
                    "expected_revision": 0,
                    "schema_id": "trainers",
                    "entity_id": "1",
                    "fields": {
                        "party_has_moves": {"kind": "bool", "value": true},
                        "party_0_moves": {
                            "kind": "list",
                            "value": [
                                {"kind": "u16", "value": 1},
                                {"kind": "u16", "value": 2},
                                {"kind": "u16", "value": 3},
                                {"kind": "u16", "value": 4}
                            ]
                        }
                    }
                }),
                &ctx,
            )
            .await
            .expect("repoint propose");
        let repoint_id = repoint_prop["id"].as_str().expect("repoint id");
        reg.dispatch(
            "changes_commit",
            json!({"project_id": "p1", "proposal_id": repoint_id}),
            &ctx,
        )
        .await
        .expect("commit repoint");

        // Rev 1 stays matched in Layer 2 with repointed pointer and custom moves.
        let opened_rev1: ProjectSnapshot = serde_json::from_value(
            reg.dispatch("project_open", json!({"project_id": "p1"}), &ctx)
                .await
                .expect("open rev 1"),
        )
        .expect("rev 1 snapshot");
        assert!(opened_rev1
            .capabilities
            .iter()
            .any(|c| c.kind == CapabilityKind::EntityEdit && c.available));

        let rev1_get = reg
            .dispatch(
                "entity_get",
                json!({"project_id": "p1", "schema_id": "trainers", "entity_id": "1"}),
                &ctx,
            )
            .await
            .expect("rev-1 entity_get");
        let repointed_ptr = rev1_get["record"]["fields"]["party_ptr"]["value"]
            .as_u64()
            .expect("repointed party_ptr");
        assert_ne!(repointed_ptr, orig_ptr);
        assert_eq!(
            rev1_get["record"]["fields"]["party_flags"]["value"],
            json!(1)
        );
        assert_eq!(
            rev1_get["record"]["fields"]["party_0_moves"]["value"],
            json!([
                {"kind": "u16", "value": 1},
                {"kind": "u16", "value": 2},
                {"kind": "u16", "value": 3},
                {"kind": "u16", "value": 4}
            ])
        );

        // Pre-move SQLite proposal stays readable with expected_revision == 0.
        let pre_move_detail = reg
            .dispatch(
                "proposal_get",
                json!({"project_id": "p1", "proposal_id": pre_move_id}),
                &ctx,
            )
            .await
            .expect("read pre-move proposal");
        assert_eq!(pre_move_detail["expected_revision"], json!(0));

        // Opening older rev 0 still shows the pre-move layout cleanly.
        let rev0_again = reg
            .dispatch(
                "entity_get",
                json!({"project_id": "p1", "schema_id": "trainers", "entity_id": "1", "rev": 0}),
                &ctx,
            )
            .await
            .expect("read older rev 0");
        assert_eq!(
            rev0_again["record"]["fields"]["party_flags"]["value"],
            json!(0)
        );
        assert_eq!(
            rev0_again["record"]["fields"]["party_ptr"]["value"],
            json!(orig_ptr)
        );

        // Pin a checkpoint at rev 1.
        let pin = reg
            .dispatch(
                "checkpoint_pin_propose",
                json!({
                    "project_id": "p1",
                    "request_id": "pin-rev1",
                    "expected_revision": 1,
                    "rev": 1,
                    "label": "After repoint"
                }),
                &ctx,
            )
            .await
            .expect("pin rev 1");
        reg.dispatch(
            "changes_commit",
            json!({"project_id": "p1", "proposal_id": pin["id"]}),
            &ctx,
        )
        .await
        .expect("commit pin");
        let checkpoints = reg
            .dispatch("checkpoint_list", json!({"project_id": "p1"}), &ctx)
            .await
            .expect("list checkpoints");
        let cp_id = checkpoints["items"][0]["id"]
            .as_str()
            .expect("checkpoint id")
            .to_owned();

        // BPS patch export for rev 1 reconstructs the repointed ROM byte-for-byte.
        let exported = reg
            .dispatch(
                "patch_export",
                json!({
                    "project_id": "p1",
                    "base_sha256": base_sha,
                    "target_rev": 1,
                    "dest_handle": "repointed.bps"
                }),
                &ctx,
            )
            .await
            .expect("export bps");
        let bps_path = exported["path"].as_str().expect("bps path");
        let bps_bytes = fs::read(bps_path).expect("read bps file");
        let (_, _, rev1_rom, _) = ctx
            .writer
            .read_project_revision("p1", Some(1))
            .await
            .expect("read rev1 rom");
        let reconstructed =
            apply_to_source(&base_rom, &bps_bytes, base_rom.len()).expect("apply bps");
        assert_eq!(reconstructed, rev1_rom);

        // Undo back to rev 0 -> rev 2 reverts cleanly to pre-move layout & pointer in Layer 2.
        let undo_prop = reg
            .dispatch(
                "changes_revert_propose",
                json!({
                    "project_id": "p1",
                    "id": "undo-repoint",
                    "request_id": "undo-repoint",
                    "target_revision": 0,
                    "expected_revision": 1
                }),
                &ctx,
            )
            .await
            .expect("propose undo");
        reg.dispatch(
            "changes_commit",
            json!({"project_id": "p1", "proposal_id": undo_prop["id"]}),
            &ctx,
        )
        .await
        .expect("commit undo");
        let opened_rev2: ProjectSnapshot = serde_json::from_value(
            reg.dispatch("project_open", json!({"project_id": "p1"}), &ctx)
                .await
                .expect("open rev 2"),
        )
        .expect("rev 2 snapshot");
        assert!(opened_rev2
            .capabilities
            .iter()
            .any(|c| c.kind == CapabilityKind::EntityEdit && c.available));
        let rev2_get = reg
            .dispatch(
                "entity_get",
                json!({"project_id": "p1", "schema_id": "trainers", "entity_id": "1"}),
                &ctx,
            )
            .await
            .expect("rev-2 entity_get");
        assert_eq!(
            rev2_get["record"]["fields"]["party_flags"]["value"],
            json!(0)
        );
        assert_eq!(
            rev2_get["record"]["fields"]["party_ptr"]["value"],
            json!(orig_ptr)
        );

        // Restore the rev-1 checkpoint -> rev 3 returns to the repointed layout in Layer 2.
        let rewind_prop = reg
            .dispatch(
                "checkpoint_rewind_propose",
                json!({
                    "project_id": "p1",
                    "request_id": "rewind-to-repoint",
                    "expected_revision": 2,
                    "checkpoint_id": cp_id
                }),
                &ctx,
            )
            .await
            .expect("propose rewind");
        reg.dispatch(
            "changes_commit",
            json!({"project_id": "p1", "proposal_id": rewind_prop["id"]}),
            &ctx,
        )
        .await
        .expect("commit rewind");
        let opened_rev3: ProjectSnapshot = serde_json::from_value(
            reg.dispatch("project_open", json!({"project_id": "p1"}), &ctx)
                .await
                .expect("open rev 3"),
        )
        .expect("rev 3 snapshot");
        assert!(opened_rev3
            .capabilities
            .iter()
            .any(|c| c.kind == CapabilityKind::EntityEdit && c.available));
        let rev3_get = reg
            .dispatch(
                "entity_get",
                json!({"project_id": "p1", "schema_id": "trainers", "entity_id": "1"}),
                &ctx,
            )
            .await
            .expect("rev-3 entity_get");
        assert_eq!(
            rev3_get["record"]["fields"]["party_flags"]["value"],
            json!(1)
        );
        assert_eq!(
            rev3_get["record"]["fields"]["party_ptr"]["value"],
            json!(repointed_ptr)
        );
    }
}

#[cfg(test)]
#[path = "entities_batch_tests.rs"]
mod entities_batch_tests;
