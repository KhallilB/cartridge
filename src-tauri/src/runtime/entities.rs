use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::runtime::project::layer1_capabilities;
use crate::runtime::registry::{add, parse, to_json, CommandRegistry, RiskLevel, RuntimeError};
use crate::sdk::{
    AdapterError, BaseProvenance, CapabilityDescriptor, CapabilityKind, EntityId, EntityRecord,
    EntitySchema, EntitySummary, GameAdapter, PlatformAdapter, ProfileMatch, RomHeader,
};

pub const DEFAULT_ENTITY_SEARCH_LIMIT: usize = 50;
pub const MAX_ENTITY_SEARCH_LIMIT: usize = 100;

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
                let (adapter, profile_id) = match_for_command(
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
                let (adapter, _) = match_for_command(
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
            let platform = Arc::clone(&platform);
            let catalog = catalog.clone();
            async move {
                let r: EntityGetParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                require_non_empty(&r.schema_id, "schema_id")?;
                require_non_empty(&r.entity_id, "entity_id")?;
                validate_rev(r.rev)?;
                let (proj, rev, rom, base_rom) =
                    c.writer.read_project_revision(&r.project_id, r.rev).await?;
                let base_slice = base_rom.as_deref().unwrap_or(&rom);
                let (adapter, _) = match_for_command(
                    "entity_get",
                    &*platform,
                    &catalog,
                    &rom,
                    BaseProvenance {
                        sha256: &proj.base_blob_sha256,
                        rom: base_slice,
                    },
                )?;
                let record = adapter
                    .read_entity(&rom, &r.schema_id, &EntityId::from(r.entity_id))
                    .map_err(|e| map_adapter_error("entity_get", e))?;
                to_json(&EntityGetResponse {
                    project_id: r.project_id,
                    rev,
                    record,
                })
            }
        },
    )
}

fn match_for_command(
    cmd: &str,
    platform: &dyn PlatformAdapter,
    catalog: &AdapterCatalog,
    rom: &[u8],
    base: BaseProvenance<'_>,
) -> Result<(Arc<dyn GameAdapter>, String), RuntimeError> {
    let header = platform
        .probe_header(rom)
        .map_err(|e| RuntimeError::InvalidParams(e.to_string()))?;
    match catalog.match_rom(&header, rom, Some(base)) {
        CatalogMatch::Matched {
            adapter,
            profile_id,
            ..
        } => Ok((adapter, profile_id)),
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

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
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

    fn build_runtime(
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
    }
}
