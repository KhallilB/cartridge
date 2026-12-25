use std::borrow::Cow;
use std::fs::{self, File};
use std::io::Read as _;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::persistence::store::{
    Project, DEFAULT_PROJECT_LIST_LIMIT, MAX_PROJECT_LIST_LIMIT, MAX_PROJECT_TITLE_LEN,
};
use crate::runtime::entities::AdapterCatalog;
use crate::runtime::field_diff::{name_changes, FieldDiff};
use crate::runtime::patch::JobSlot;
use crate::runtime::registry::{
    add, parse, require_between, require_non_empty, require_not_negative, to_json, CallerKind,
    CommandRegistry, RiskLevel, RuntimeError,
};
use crate::runtime::version_names::{name_versions, MAX_REVISION_LIST_LIMIT};
use crate::runtime::writer::probe_rom_bytes;
pub use crate::runtime::writer::{
    LayerSummary, PagedList, ProjectListItem, ProjectListResponse, RomLibraryEntry,
    RomLibraryResponse, RomProbeResult,
};
use crate::sdk::{
    BaseProvenance, ByteDiffHunk, CapabilityDescriptor, CapabilityKind, PlatformAdapter, RomHeader,
    UNKNOWN_GAME,
};

/// Maximum bytes returned by a single `rom_read_region` JSON call.
pub const MAX_READ_REGION_BYTES: usize = 4096;

/// Maximum diff hunks returned by a single `rom_diff` JSON call.
pub const MAX_DIFF_HUNKS: usize = 256;

/// Maximum total diff bytes (`base_bytes + new_bytes`) serialized by a single `rom_diff` call.
pub const MAX_DIFF_BYTES: usize = 4096;

/// Maximum `.gba` file size accepted by `project_import` (32 MiB hardware ceiling).
pub const MAX_ROM_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSnapshot {
    pub project: Project,
    pub header: RomHeader,
    pub head_blob_sha256: String,
    pub capabilities: Vec<CapabilityDescriptor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RomRegion {
    pub project_id: String,
    pub rev: i64,
    pub offset: usize,
    pub len: usize,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RomDiff {
    pub project_id: String,
    pub from_rev: i64,
    pub to_rev: i64,
    pub hunks: Vec<ByteDiffHunk>,
    pub total_hunks: usize,
    pub truncated: bool,
    pub next_offset: Option<usize>,
    pub fields: FieldDiff,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportParams {
    id: String,
    rom_path: String,
    title: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PageParams {
    offset: Option<usize>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProbeParams {
    rom_path: Option<String>,
    base_blob_sha256: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateFromBaseParams {
    id: String,
    title: String,
    base_blob_sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameParams {
    project_id: String,
    title: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectIdParams {
    project_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevisionListParams {
    project_id: String,
    before_rev: Option<i64>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadRegionParams {
    project_id: String,
    offset: usize,
    len: usize,
    rev: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiffParams {
    project_id: String,
    from_rev: i64,
    to_rev: i64,
    start_offset: Option<usize>,
    max_hunks: Option<usize>,
    max_bytes: Option<usize>,
}

/// Deterministic Layer 1 capability set; Layer 2 profile matching layers on top in CRT-018.
pub fn layer1_capabilities() -> Vec<CapabilityDescriptor> {
    vec![
        cap(CapabilityKind::HexInspect, true, None),
        cap(CapabilityKind::ByteDiff, true, None),
        cap(CapabilityKind::EntityRead, false, Some(UNKNOWN_GAME)),
        cap(CapabilityKind::EntityEdit, false, Some(UNKNOWN_GAME)),
        cap(CapabilityKind::MapView, false, Some(UNKNOWN_GAME)),
        cap(CapabilityKind::PatchExport, true, None),
        cap(CapabilityKind::Playtest, true, None),
    ]
}

pub fn register_project_commands(
    reg: &mut CommandRegistry,
    platform: Arc<dyn PlatformAdapter>,
) -> Result<(), RuntimeError> {
    register_project_commands_with_adapters(reg, platform, AdapterCatalog::default())
}

pub fn register_project_commands_with_adapters(
    reg: &mut CommandRegistry,
    platform: Arc<dyn PlatformAdapter>,
    catalog: AdapterCatalog,
) -> Result<(), RuntimeError> {
    let p_import = Arc::clone(&platform);
    let c_import = catalog.clone();
    add(
        reg,
        "project_import",
        "Add a .gba file as a new project. Cartridge works on its own copy and never changes the file.",
        RiskLevel::CommitMutation,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["id", "rom_path"],
            "properties": {
                "id": {"type": "string", "minLength": 1},
                "rom_path": {"type": "string", "minLength": 1},
                "title": {"type": "string", "minLength": 1}
            }
        }),
        move |p, c| {
            let platform = Arc::clone(&p_import);
            let catalog = c_import.clone();
            async move {
                let r: ImportParams = parse(p)?;
                require_non_empty(&r.id, "id")?;
                require_non_empty(&r.rom_path, "rom_path")?;
                if let Some(ref title) = r.title {
                    require_non_empty(title, "title")?;
                }
                let path = PathBuf::from(&r.rom_path);
                let rom = tokio::task::spawn_blocking(move || read_rom_readonly(path))
                    .await
                    .map_err(|e| RuntimeError::Internal(format!("rom reader join error: {e}")))??;
                let header = platform
                    .probe_header(&rom)
                    .map_err(|e| RuntimeError::InvalidParams(e.to_string()))?;
                let capabilities = catalog.resolve_capabilities(
                    &header,
                    &rom,
                    Some(BaseProvenance {
                        sha256: &header.sha256,
                        rom: &rom,
                    }),
                );
                let title = match r.title {
                    Some(t) => t,
                    None if !header.title.trim().is_empty() => header.title.clone(),
                    None => "Untitled game".into(),
                };
                let project = c.writer.import_project(&r.id, &title, rom).await?;
                let head_sha = project.base_blob_sha256.clone();
                to_json(&snapshot(project, header, head_sha, capabilities))
            }
        },
    )?;

    let (p_list, c_list) = (Arc::clone(&platform), catalog.clone());
    add(
        reg,
        "project_list",
        "List the projects, newest first, and whether Cartridge knows each game.",
        RiskLevel::ReadOnly,
        page_schema(),
        move |p, c| {
            let (pl, cat) = (Arc::clone(&p_list), c_list.clone());
            async move {
                let (off, lim) = parse_page(p)?;
                to_json(&c.writer.list_projects_page(off, lim, pl, cat).await?)
            }
        },
    )?;

    let (p_lib, c_lib) = (Arc::clone(&platform), catalog.clone());
    add(
        reg,
        "rom_library_list",
        "List the game files in the library, whether Cartridge knows each one, and how many projects use it.",
        RiskLevel::ReadOnly,
        page_schema(),
        move |p, c| {
            let (pl, cat) = (Arc::clone(&p_lib), c_lib.clone());
            async move {
                let (off, lim) = parse_page(p)?;
                to_json(&c.writer.list_rom_library(off, lim, pl, cat).await?)
            }
        },
    )?;

    let (p_probe, c_probe) = (Arc::clone(&platform), catalog.clone());
    add(
        reg,
        "rom_probe",
        "Check a game file in the library (base_blob_sha256) without changing anything. Only the app can check a file by path.",
        RiskLevel::ReadOnly,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": [],
            "properties": {
                "rom_path": {"type": "string", "minLength": 1},
                "base_blob_sha256": {"type": "string", "minLength": 64, "maxLength": 64}
            }
        }),
        move |p, c| {
            let (platform, catalog) = (Arc::clone(&p_probe), c_probe.clone());
            async move {
                let r: ProbeParams = parse(p)?;
                match (r.rom_path, r.base_blob_sha256) {
                    (Some(rom_path), None) => {
                        if c.caller != CallerKind::Ui {
                            return Err(RuntimeError::LocalApprovalRequired {
                                command: "rom_probe".into(),
                            });
                        }
                        require_non_empty(&rom_path, "rom_path")?;
                        let path = PathBuf::from(&rom_path);
                        let rom = tokio::task::spawn_blocking(move || read_rom_readonly(path))
                            .await
                            .map_err(|e| {
                                RuntimeError::Internal(format!("rom reader join error: {e}"))
                            })??;
                        let res = probe_rom_bytes(&rom, platform.as_ref(), &catalog)
                            .map_err(RuntimeError::InvalidParams)?;
                        to_json(&res)
                    }
                    (None, Some(sha)) => {
                        require_non_empty(&sha, "base_blob_sha256")?;
                        to_json(&c.writer.probe_base_blob(&sha, platform, catalog).await?)
                    }
                    _ => Err(RuntimeError::InvalidParams(
                        "provide exactly one of rom_path or base_blob_sha256".into(),
                    )),
                }
            }
        },
    )?;

    let (p_cfb, c_cfb) = (Arc::clone(&platform), catalog.clone());
    add(
        reg,
        "project_create_from_base",
        "Start a new project from a game file in the library.",
        RiskLevel::CommitMutation,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["id", "title", "base_blob_sha256"],
            "properties": {
                "id": {"type": "string", "minLength": 1},
                "title": {"type": "string", "minLength": 1, "maxLength": MAX_PROJECT_TITLE_LEN},
                "base_blob_sha256": {"type": "string", "minLength": 64, "maxLength": 64}
            }
        }),
        move |p, c| {
            let (pl, cat) = (Arc::clone(&p_cfb), c_cfb.clone());
            async move {
                let r: CreateFromBaseParams = parse(p)?;
                require_non_empty(&r.id, "id")?;
                require_non_empty(&r.title, "title")?;
                require_non_empty(&r.base_blob_sha256, "base_blob_sha256")?;
                let (proj, hdr, sha, caps) = c
                    .writer
                    .create_project_from_base(&r.id, &r.title, &r.base_blob_sha256, pl, cat)
                    .await?;
                to_json(&snapshot(proj, hdr, sha, caps))
            }
        },
    )?;

    add(
        reg,
        "project_rename",
        "Rename a project.",
        RiskLevel::CommitMutation,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "title"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "title": {"type": "string", "minLength": 1, "maxLength": MAX_PROJECT_TITLE_LEN}
            }
        }),
        |p, c| async move {
            let r: RenameParams = parse(p)?;
            require_non_empty(&r.project_id, "project_id")?;
            require_non_empty(&r.title, "title")?;
            to_json(&c.writer.rename_project(&r.project_id, &r.title).await?)
        },
    )?;

    add(
        reg,
        "project_delete",
        "Delete a project with its versions and checkpoints. The game file stays in the library.",
        RiskLevel::CommitMutation,
        project_id_schema(),
        |p, c| async move {
            let r: ProjectIdParams = parse(p)?;
            require_non_empty(&r.project_id, "project_id")?;
            let deleted = c.writer.delete_project(&r.project_id).await?;
            to_json(&json!({
                "deleted_project_id": deleted.id,
                "base_blob_sha256": deleted.base_blob_sha256
            }))
        },
    )?;

    let p_open = Arc::clone(&platform);
    let c_open = catalog.clone();
    add(
        reg,
        "project_open",
        "Open a project, after checking that its game files are intact.",
        RiskLevel::Control,
        project_id_schema(),
        move |p, c| {
            let platform = Arc::clone(&p_open);
            let catalog = c_open.clone();
            async move {
                let r: ProjectIdParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                let (project, header, head_sha, capabilities) = c
                    .writer
                    .open_project(&r.project_id, platform, catalog)
                    .await?;
                to_json(&snapshot(project, header, head_sha, capabilities))
            }
        },
    )?;

    let p_get = Arc::clone(&platform);
    let c_get = catalog.clone();
    add(
        reg,
        "project_get",
        "Read a project: its game, its latest version (head_rev), and what Cartridge can do with it.",
        RiskLevel::ReadOnly,
        project_id_schema(),
        move |p, c| {
            let platform = Arc::clone(&p_get);
            let catalog = c_get.clone();
            async move {
                let r: ProjectIdParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                let (project, header, head_sha, capabilities) = c
                    .writer
                    .get_project_head(&r.project_id, platform, catalog)
                    .await?;
                to_json(&snapshot(project, header, head_sha, capabilities))
            }
        },
    )?;

    let p_newest = Arc::clone(&platform);
    add(
        reg,
        "project_newest_openable",
        "Find the newest version that opens, for a project whose latest version doesn't.",
        RiskLevel::ReadOnly,
        project_id_schema(),
        move |p, c| {
            let platform = Arc::clone(&p_newest);
            async move {
                let r: ProjectIdParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                let found = c.writer.newest_openable(&r.project_id, platform).await?;
                let (head_rev, rev) = found;
                to_json(&json!({"head_rev": head_rev, "rev": rev}))
            }
        },
    )?;

    let p_caps = Arc::clone(&platform);
    let games = (platform, catalog.clone());
    let diff_games = games.clone();
    add(
        reg,
        "project_capabilities",
        "List what Cartridge can do with this game, and why it can't do the rest.",
        RiskLevel::ReadOnly,
        project_id_schema(),
        move |p, c| {
            let platform = Arc::clone(&p_caps);
            let catalog = catalog.clone();
            async move {
                let r: ProjectIdParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                let (_, _, _, capabilities) = c
                    .writer
                    .get_project_head(&r.project_id, platform, catalog)
                    .await?;
                to_json(&capabilities)
            }
        },
    )?;

    let p_read = Arc::clone(&games.0);
    add(
        reg,
        "rom_read_region",
        "Read bytes from one version of the game. This works for every game, even one Cartridge doesn't know.",
        RiskLevel::ReadOnly,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "offset", "len"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "offset": {"type": "integer", "minimum": 0},
                "len": {"type": "integer", "minimum": 0, "maximum": MAX_READ_REGION_BYTES},
                "rev": {"type": "integer", "minimum": 0}
            }
        }),
        move |p, c| {
            let platform = Arc::clone(&p_read);
            async move {
                let r: ReadRegionParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                if r.len > MAX_READ_REGION_BYTES {
                    return Err(RuntimeError::InvalidParams(format!(
                        "len can be at most {MAX_READ_REGION_BYTES}"
                    )));
                }
                if r.offset.checked_add(r.len).is_none() {
                    return Err(RuntimeError::InvalidParams("This goes past the end of the game file".into()));
                }
                if let Some(rev) = r.rev {
                    require_not_negative(rev, "rev")?;
                }
                let (rev, rom) = c.writer.read_revision_blob(&r.project_id, r.rev).await?;
                let bytes = platform
                    .read_region(&rom, r.offset, r.len)
                    .map_err(|e| RuntimeError::InvalidParams(e.to_string()))?;
                to_json(&RomRegion {
                    project_id: r.project_id,
                    rev,
                    offset: r.offset,
                    len: bytes.len(),
                    bytes,
                })
            }
        },
    )?;

    add(
        reg,
        "rom_diff",
        r#"Compare two versions of the game. Say what changed from "fields.changes", which gives each value that changed, its record, and what it was before and after. Use before_name and after_name for the values that have them. "hunks" lists the same changes as bytes. Don't guess what the bytes in "fields.unnamed" do: say you don't know. The same goes for every byte when "fields.status" is "unavailable". While next_offset is set, call again with it as start_offset. If "fields.omitted" is above 0, ask again with a smaller max_hunks or max_bytes."#,
        RiskLevel::ReadOnly,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "from_rev", "to_rev"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "from_rev": {"type": "integer", "minimum": 0},
                "to_rev": {"type": "integer", "minimum": 0},
                "start_offset": {"type": "integer", "minimum": 0},
                "max_hunks": {"type": "integer", "minimum": 1, "maximum": MAX_DIFF_HUNKS},
                "max_bytes": {"type": "integer", "minimum": 2, "maximum": MAX_DIFF_BYTES}
            }
        }),
        move |p, c| {
            let (platform, catalog) = diff_games.clone();
            async move {
                let r: DiffParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                require_not_negative(r.from_rev, "from_rev")?;
                require_not_negative(r.to_rev, "to_rev")?;
                let max_hunks = r.max_hunks.unwrap_or(MAX_DIFF_HUNKS);
                require_between(max_hunks, (1, MAX_DIFF_HUNKS), "max_hunks")?;
                let max_bytes = r.max_bytes.unwrap_or(MAX_DIFF_BYTES);
                require_between(max_bytes, (2, MAX_DIFF_BYTES), "max_bytes")?;
                let (project, from_rom, to_opt) = c
                    .writer
                    .read_revision_pair(&r.project_id, r.from_rev, r.to_rev)
                    .await?;
                let bounded = match &to_opt {
                    None => crate::sdk::BoundedDiff {
                        hunks: Vec::new(),
                        total_hunks: 0,
                        truncated: false,
                        next_offset: None,
                    },
                    Some(to_rom) => platform
                        .diff_bounded(
                            &from_rom,
                            to_rom,
                            r.start_offset.unwrap_or(0),
                            max_hunks,
                            max_bytes,
                        )
                        .map_err(|e| RuntimeError::InvalidParams(e.to_string()))?,
                };
                let to_rom = to_opt.as_deref().unwrap_or(&from_rom);
                let base_rom = if r.from_rev == 0 || bounded.hunks.is_empty() {
                    Ok(Cow::Borrowed(from_rom.as_slice()))
                } else if r.to_rev == 0 {
                    Ok(Cow::Borrowed(to_rom))
                } else {
                    let base = c.writer.read_revision_blob(&r.project_id, Some(0)).await;
                    base.map(|(_, rom)| Cow::Owned(rom))
                };
                let fields = match &base_rom {
                    Ok(rom) => {
                        let base = BaseProvenance {
                            sha256: &project.base_blob_sha256,
                            rom,
                        };
                        name_changes(
                            &*platform,
                            &catalog,
                            base,
                            &from_rom,
                            to_rom,
                            &bounded.hunks,
                        )
                    }
                    Err(e) => FieldDiff::unavailable(e),
                };
                to_json(&RomDiff {
                    project_id: r.project_id,
                    from_rev: r.from_rev,
                    to_rev: r.to_rev,
                    hunks: bounded.hunks,
                    total_hunks: bounded.total_hunks,
                    truncated: bounded.truncated,
                    next_offset: bounded.next_offset,
                    fields,
                })
            }
        },
    )?;

    // Each may hold two copies of a game, so a second request waits for the first.
    let naming = JobSlot::new();
    add(
        reg,
        "revision_list",
        "List the saved versions, oldest first, each with a name for what changed in it. The person sees the same names, so use them together with the version number. When name_by_agent is true, the name is an agent's own sentence, which Cartridge hasn't checked. Version 0 is the original game. A long list holds only the newest: if its first rev isn't 0, call again with that rev as before_rev.",
        RiskLevel::ReadOnly,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "before_rev": {"type": "integer", "minimum": 0},
                "limit": {"type": "integer", "minimum": 1, "maximum": MAX_REVISION_LIST_LIMIT}
            }
        }),
        move |p, c| {
            let (games, naming) = (games.clone(), naming.clone());
            async move {
                let r: RevisionListParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                let limit = r.limit.unwrap_or(MAX_REVISION_LIST_LIMIT);
                require_between(limit, (1, MAX_REVISION_LIST_LIMIT), "limit")?;
                let before = r.before_rev.unwrap_or(i64::MAX);
                require_not_negative(before, "before_rev")?;
                let job = async move {
                    let history = c.writer.read_history(&r.project_id, before, limit).await?;
                    // Reading many versions of a game takes a while.
                    let named =
                        tokio::task::spawn_blocking(move || name_versions(&history, &games));
                    to_json(&named.await.map_err(|e| RuntimeError::Internal(e.to_string()))?)
                };
                naming.run(job).await
            }
        },
    )?;

    add(
        reg,
        "proposal_list",
        "List the suggestions, oldest first, and what became of each. One that a newer suggestion replaced is rejected with the reason \"replaced_by:\" and the newer one's id. The person didn't turn it down.",
        RiskLevel::ReadOnly,
        project_id_schema(),
        |p, c| async move {
            let r: ProjectIdParams = parse(p)?;
            require_non_empty(&r.project_id, "project_id")?;
            let props = c.writer.list_proposals(&r.project_id).await?;
            to_json(&props)
        },
    )
}

fn page_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": [],
        "properties": {
            "offset": {"type": "integer", "minimum": 0},
            "limit": {"type": "integer", "minimum": 1, "maximum": MAX_PROJECT_LIST_LIMIT}
        }
    })
}

fn parse_page(p: Value) -> Result<(usize, usize), RuntimeError> {
    let r: PageParams = parse(p)?;
    let lim = r.limit.unwrap_or(DEFAULT_PROJECT_LIST_LIMIT);
    require_between(lim, (1, MAX_PROJECT_LIST_LIMIT), "limit")?;
    Ok((r.offset.unwrap_or(0), lim))
}

fn read_rom_readonly(path: PathBuf) -> Result<Vec<u8>, RuntimeError> {
    // Reject non-regular files (e.g. FIFOs/directories) before open() can block.
    check_rom_metadata(
        &fs::metadata(&path).map_err(|e| {
            RuntimeError::InvalidParams(format!("The game file can't be read: {e}"))
        })?,
    )?;
    let file = File::open(&path)
        .map_err(|e| RuntimeError::InvalidParams(format!("The game file can't be read: {e}")))?;
    let meta = file
        .metadata()
        .map_err(|e| RuntimeError::InvalidParams(format!("The game file can't be read: {e}")))?;
    check_rom_metadata(&meta)?;
    let cap = usize::try_from(meta.len()).unwrap_or(0).min(MAX_ROM_BYTES);
    let mut bytes = Vec::with_capacity(cap);
    // Bound reads to MAX_ROM_BYTES + 1 so a growing file cannot exhaust memory.
    let limit = (MAX_ROM_BYTES as u64).saturating_add(1);
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|e| RuntimeError::InvalidParams(format!("The game file can't be read: {e}")))?;
    if bytes.len() > MAX_ROM_BYTES {
        return Err(RuntimeError::InvalidParams(format!(
            "The game file is larger than {MAX_ROM_BYTES} bytes"
        )));
    }
    Ok(bytes)
}

fn check_rom_metadata(meta: &fs::Metadata) -> Result<(), RuntimeError> {
    if !meta.is_file() {
        return Err(RuntimeError::InvalidParams(
            "Choose a file, not a folder".into(),
        ));
    }
    if meta.len() > MAX_ROM_BYTES as u64 {
        return Err(RuntimeError::InvalidParams(format!(
            "The game file is larger than {MAX_ROM_BYTES} bytes"
        )));
    }
    Ok(())
}

fn snapshot(
    project: Project,
    header: RomHeader,
    head_blob_sha256: String,
    capabilities: Vec<CapabilityDescriptor>,
) -> ProjectSnapshot {
    ProjectSnapshot {
        project,
        header,
        head_blob_sha256,
        capabilities,
    }
}

fn project_id_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["project_id"],
        "properties": {
            "project_id": {"type": "string", "minLength": 1}
        }
    })
}

fn cap(kind: CapabilityKind, available: bool, reason: Option<&str>) -> CapabilityDescriptor {
    CapabilityDescriptor {
        kind,
        available,
        reason: reason.map(ToOwned::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
    use std::sync::Arc;

    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::adapters::gba_platform::GbaPlatformAdapter;
    use crate::homebrew_fixture::{build_homebrew_rom, EXPECTED_SHA256};
    use crate::persistence::blobs::BlobStore;
    use crate::persistence::store::ProjectStore;
    use crate::runtime::events::{EventBus, StudioEventKind};
    use crate::runtime::registry::{register_core_commands, CallerKind, CommandContext};
    use crate::runtime::writer::ProjectWriter;
    use crate::sdk::CapabilityKind;

    pub(super) struct TempDir(pub(super) PathBuf);

    impl TempDir {
        pub(super) fn new(label: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "cartridge-project-{label}-{}-{id}",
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

    fn sha256_file(path: &Path) -> String {
        let bytes = fs::read(path).expect("read file");
        let digest = Sha256::digest(&bytes);
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub(super) fn build_runtime(
        dir: &Path,
        clock: Arc<AtomicI64>,
    ) -> (Arc<CommandRegistry>, CommandContext) {
        let store = ProjectStore::open_unchecked(dir).expect("open store");
        let events = EventBus::default();
        let writer = ProjectWriter::spawn_with_clock(
            store,
            events.clone(),
            Arc::new(move || clock.load(Ordering::SeqCst)),
        )
        .expect("spawn writer");
        let mut reg = CommandRegistry::new();
        register_core_commands(&mut reg).expect("register core");
        register_project_commands(&mut reg, Arc::new(GbaPlatformAdapter::new()))
            .expect("register project");
        let ctx = CommandContext {
            caller: CallerKind::Ui,
            active_capabilities: BTreeSet::new(),
            writer,
            events,
        };
        (Arc::new(reg), ctx)
    }

    pub(super) fn blob_count(dir: &Path) -> usize {
        let root = dir.join("blobs").join("sha256");
        if !root.exists() {
            return 0;
        }
        fs::read_dir(root)
            .expect("read blob dir")
            .filter_map(Result::ok)
            .count()
    }

    #[tokio::test]
    async fn project_import_reads_source_readonly_and_fails_closed_on_invalid_inputs() {
        let dir = TempDir::new("import");
        let (reg, ctx) = build_runtime(&dir.0, Arc::new(AtomicI64::new(100)));
        let mut rx = ctx.events.subscribe();

        // Missing file fails closed with zero partial blobs or events.
        let missing = reg
            .dispatch(
                "project_import",
                json!({
                    "id": "p-missing",
                    "rom_path": dir.0.join("does-not-exist.gba").to_string_lossy()
                }),
                &ctx,
            )
            .await
            .expect_err("missing file must fail");
        assert_eq!(missing.code(), "INVALID_PARAMS");
        assert_eq!(blob_count(&dir.0), 0);
        assert!(rx.try_recv().is_err());

        // Directory path fails closed.
        let dir_err = reg
            .dispatch(
                "project_import",
                json!({
                    "id": "p-dir",
                    "rom_path": dir.0.to_string_lossy()
                }),
                &ctx,
            )
            .await
            .expect_err("directory must fail");
        assert_eq!(dir_err.code(), "INVALID_PARAMS");
        assert_eq!(blob_count(&dir.0), 0);

        // Non-GBA file (bad checksum) fails closed.
        let bad_rom_path = dir.0.join("bad.gba");
        let mut bad_bytes = build_homebrew_rom();
        bad_bytes[0xBD] ^= 0xFF;
        fs::write(&bad_rom_path, &bad_bytes).expect("write bad rom");
        let bad_err = reg
            .dispatch(
                "project_import",
                json!({
                    "id": "p-bad",
                    "rom_path": bad_rom_path.to_string_lossy()
                }),
                &ctx,
            )
            .await
            .expect_err("bad checksum must fail");
        assert_eq!(bad_err.code(), "INVALID_PARAMS");
        assert_eq!(blob_count(&dir.0), 0);
        assert!(ctx.writer.get_project("p-bad").await.is_err());
        assert!(rx.try_recv().is_err());

        // Oversized (> 32 MiB) sparse file fails closed without allocating a blob.
        let big_path = dir.0.join("oversized.gba");
        let f = File::create(&big_path).expect("create sparse file");
        f.set_len((MAX_ROM_BYTES as u64) + 1).expect("set len");
        let big_err = reg
            .dispatch(
                "project_import",
                json!({
                    "id": "p-big",
                    "rom_path": big_path.to_string_lossy()
                }),
                &ctx,
            )
            .await
            .expect_err("oversized file must fail");
        assert_eq!(big_err.code(), "INVALID_PARAMS");
        assert_eq!(blob_count(&dir.0), 0);
        assert!(rx.try_recv().is_err());

        // Valid clean-room homebrew ROM imports read-only and emits ProjectOpened.
        let rom_path = dir.0.join("homebrew.gba");
        fs::write(&rom_path, build_homebrew_rom()).expect("write homebrew");
        let before_sha = sha256_file(&rom_path);
        assert_eq!(before_sha, EXPECTED_SHA256);

        let val = reg
            .dispatch(
                "project_import",
                json!({
                    "id": "proj-hb",
                    "rom_path": rom_path.to_string_lossy()
                }),
                &ctx,
            )
            .await
            .expect("import homebrew");
        let snap: ProjectSnapshot = serde_json::from_value(val).expect("parse snapshot");
        assert_eq!(snap.project.id, "proj-hb");
        assert_eq!(snap.project.title, "CARTRIDGE_HB");
        assert_eq!(snap.project.base_blob_sha256, EXPECTED_SHA256);
        assert_eq!(snap.project.head_rev, 0);
        assert_eq!(snap.head_blob_sha256, EXPECTED_SHA256);
        assert_eq!(snap.header.game_code, "CHB0");

        // Source file is byte-identical after import.
        assert_eq!(sha256_file(&rom_path), before_sha);

        // Immutable blob and rev 0 exist.
        let blobs = BlobStore::open(&dir.0).expect("open blobs");
        assert_eq!(
            blobs.read_verified(EXPECTED_SHA256).expect("read base"),
            build_homebrew_rom()
        );
        let revs = ctx.writer.list_revisions("proj-hb").await.expect("revs");
        assert_eq!(revs.len(), 1);
        assert_eq!(revs[0].rev, 0);

        // ProjectOpened and auto-pinned CheckpointPinned events emitted after commit.
        let ev = rx.try_recv().expect("project.opened event");
        assert_eq!(ev.kind, StudioEventKind::ProjectOpened);
        assert_eq!(ev.project_id, "proj-hb");
        let chk = rx.try_recv().expect("checkpoint.pinned event");
        assert_eq!(chk.kind, StudioEventKind::CheckpointPinned);
        assert_eq!(chk.payload["label"], "Initial import");
        assert_eq!(chk.payload["kind"], "auto");
        assert!(rx.try_recv().is_err());
        assert_eq!(blob_count(&dir.0), 1);

        // Duplicate project id fails closed with zero extra events.
        let dup = reg
            .dispatch(
                "project_import",
                json!({
                    "id": "proj-hb",
                    "rom_path": rom_path.to_string_lossy()
                }),
                &ctx,
            )
            .await
            .expect_err("duplicate id must fail");
        assert_eq!(dup.code(), "INVALID_PARAMS");
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn project_import_rejects_mcp_agent_before_touching_filesystem() {
        let dir = TempDir::new("mcp-reject");
        let (reg, mut ctx) = build_runtime(&dir.0, Arc::new(AtomicI64::new(100)));
        ctx.caller = CallerKind::McpAgent {
            client_id: "agent-1".into(),
        };

        let err = reg
            .dispatch(
                "project_import",
                json!({
                    "id": "proj-mcp",
                    "rom_path": "/etc/passwd"
                }),
                &ctx,
            )
            .await
            .expect_err("MCP agent must be blocked from project_import");
        assert_eq!(err.code(), "LOCAL_APPROVAL_REQUIRED");
        assert_eq!(blob_count(&dir.0), 0);
    }

    #[tokio::test]
    async fn read_commands_and_bounded_rom_region_round_trip() {
        let dir = TempDir::new("reads");
        let (reg, ctx) = build_runtime(&dir.0, Arc::new(AtomicI64::new(100)));

        let rom_path = dir.0.join("homebrew.gba");
        fs::write(&rom_path, build_homebrew_rom()).expect("write homebrew");
        reg.dispatch(
            "project_import",
            json!({
                "id": "proj-1",
                "title": "Custom Title",
                "rom_path": rom_path.to_string_lossy()
            }),
            &ctx,
        )
        .await
        .expect("import");

        // project_get returns snapshot without emitting events.
        let mut rx = ctx.events.subscribe();
        let got: ProjectSnapshot = serde_json::from_value(
            reg.dispatch("project_get", json!({"project_id": "proj-1"}), &ctx)
                .await
                .expect("project_get"),
        )
        .expect("snapshot");
        assert_eq!(got.project.title, "Custom Title");
        assert!(rx.try_recv().is_err());

        // project_open emits ProjectOpened.
        let opened: ProjectSnapshot = serde_json::from_value(
            reg.dispatch("project_open", json!({"project_id": "proj-1"}), &ctx)
                .await
                .expect("project_open"),
        )
        .expect("snapshot");
        assert_eq!(opened, got);
        let ev = rx.try_recv().expect("opened event");
        assert_eq!(ev.kind, StudioEventKind::ProjectOpened);

        // project_capabilities returns deterministic Layer 1 descriptors.
        let caps: Vec<CapabilityDescriptor> = serde_json::from_value(
            reg.dispatch(
                "project_capabilities",
                json!({"project_id": "proj-1"}),
                &ctx,
            )
            .await
            .expect("project_capabilities"),
        )
        .expect("caps");
        assert!(caps
            .iter()
            .any(|c| c.kind == CapabilityKind::HexInspect && c.available));
        assert!(caps
            .iter()
            .any(|c| c.kind == CapabilityKind::ByteDiff && c.available));
        assert!(caps
            .iter()
            .any(|c| c.kind == CapabilityKind::EntityEdit && !c.available));

        // rom_read_region returns bounded slice and rejects oversized/oob/overflow.
        let region: RomRegion = serde_json::from_value(
            reg.dispatch(
                "rom_read_region",
                json!({"project_id": "proj-1", "offset": 0xA0, "len": 12}),
                &ctx,
            )
            .await
            .expect("read title"),
        )
        .expect("region");
        assert_eq!(region.rev, 0);
        assert_eq!(region.bytes, b"CARTRIDGE_HB");

        let too_large = reg
            .dispatch(
                "rom_read_region",
                json!({"project_id": "proj-1", "offset": 0, "len": MAX_READ_REGION_BYTES + 1}),
                &ctx,
            )
            .await
            .expect_err("oversized read must fail");
        assert_eq!(too_large.code(), "INVALID_PARAMS");

        let oob = reg
            .dispatch(
                "rom_read_region",
                json!({"project_id": "proj-1", "offset": 250, "len": 16}),
                &ctx,
            )
            .await
            .expect_err("oob read must fail");
        assert_eq!(oob.code(), "INVALID_PARAMS");

        // Stage two proposals (commit one, keep one pending) and check revision_list, proposal_list, rom_diff.
        reg.dispatch(
            "changes_propose",
            json!({
                "id": "prop-b",
                "project_id": "proj-1",
                "request_id": "req-b",
                "expected_revision": 0,
                "what_changes": "Something in the test game changes",
                "patches": [{"name": "Test part", "offset": 0x10, "bytes": [0xAB, 0xCD]}]
            }),
            &ctx,
        )
        .await
        .expect("propose b");
        reg.dispatch(
            "changes_propose",
            json!({
                "id": "prop-a",
                "project_id": "proj-1",
                "request_id": "req-a",
                "expected_revision": 0,
                "what_changes": "Something in the test game changes",
                "patches": [{"name": "Test part", "offset": 0x20, "bytes": [0xEF]}]
            }),
            &ctx,
        )
        .await
        .expect("propose a");
        reg.dispatch(
            "changes_commit",
            json!({"project_id": "proj-1", "proposal_id": "prop-b"}),
            &ctx,
        )
        .await
        .expect("commit b");

        let revs: Vec<Value> = serde_json::from_value(
            reg.dispatch("revision_list", json!({"project_id": "proj-1"}), &ctx)
                .await
                .expect("revision_list"),
        )
        .expect("revs");
        assert_eq!(revs.len(), 2);
        assert_eq!(revs[0].get("rev").and_then(Value::as_i64), Some(0));
        assert_eq!(revs[1].get("rev").and_then(Value::as_i64), Some(1));

        let props: Vec<Value> = serde_json::from_value(
            reg.dispatch("proposal_list", json!({"project_id": "proj-1"}), &ctx)
                .await
                .expect("proposal_list"),
        )
        .expect("props");
        assert_eq!(props.len(), 2);
        fn prop_key(v: &Value) -> (i64, &str) {
            (
                v.get("created_at").and_then(Value::as_i64).expect("t"),
                v.get("id").and_then(Value::as_str).expect("id"),
            )
        }
        assert!(
            prop_key(&props[0]) < prop_key(&props[1]),
            "proposals must be ordered by created_at ASC, id ASC"
        );
        let ids: BTreeSet<&str> = props.iter().map(|v| prop_key(v).1).collect();
        assert_eq!(ids, BTreeSet::from(["prop-a", "prop-b"]));

        let diff: RomDiff = serde_json::from_value(
            reg.dispatch(
                "rom_diff",
                json!({"project_id": "proj-1", "from_rev": 0, "to_rev": 1}),
                &ctx,
            )
            .await
            .expect("rom_diff"),
        )
        .expect("diff");
        assert_eq!(diff.hunks.len(), 1);
        assert_eq!(diff.hunks[0].offset, 0x10);
        assert_eq!(diff.hunks[0].new_bytes, vec![0xAB, 0xCD]);
    }

    #[tokio::test]
    async fn restart_recovery_restores_base_head_revisions_and_latest_blob() {
        let dir = TempDir::new("restart");
        let rom_path = dir.0.join("homebrew.gba");
        fs::write(&rom_path, build_homebrew_rom()).expect("write homebrew");

        let (expected_head_sha, expected_revs) = {
            let (reg, ctx) = build_runtime(&dir.0, Arc::new(AtomicI64::new(100)));
            reg.dispatch(
                "project_import",
                json!({"id": "proj-recover", "rom_path": rom_path.to_string_lossy()}),
                &ctx,
            )
            .await
            .expect("import");
            reg.dispatch(
                "changes_propose",
                json!({
                    "id": "prop-1",
                    "project_id": "proj-recover",
                    "request_id": "req-1",
                    "expected_revision": 0,
                    "what_changes": "Something in the test game changes",
                    "patches": [{"name": "Test part", "offset": 0x40, "bytes": [0xDE, 0xAD, 0xBE, 0xEF]}]
                }),
                &ctx,
            )
            .await
            .expect("propose");
            let rev = reg
                .dispatch(
                    "changes_commit",
                    json!({"project_id": "proj-recover", "proposal_id": "prop-1"}),
                    &ctx,
                )
                .await
                .expect("commit");
            let head_sha = rev
                .get("blob_sha256")
                .and_then(Value::as_str)
                .expect("head sha")
                .to_owned();
            let revs = reg
                .dispatch("revision_list", json!({"project_id": "proj-recover"}), &ctx)
                .await
                .expect("revs");
            (head_sha, revs)
        };

        // Reopen fresh SQLite store, writer, and registry from the same directory.
        let (reg, ctx) = build_runtime(&dir.0, Arc::new(AtomicI64::new(200)));
        let reopened: ProjectSnapshot = serde_json::from_value(
            reg.dispatch("project_open", json!({"project_id": "proj-recover"}), &ctx)
                .await
                .expect("project_open after restart"),
        )
        .expect("snapshot");
        assert_eq!(reopened.project.base_blob_sha256, EXPECTED_SHA256);
        assert_eq!(reopened.project.head_rev, 1);
        assert_eq!(reopened.head_blob_sha256, expected_head_sha);

        let restored_revs = reg
            .dispatch("revision_list", json!({"project_id": "proj-recover"}), &ctx)
            .await
            .expect("revs after restart");
        assert_eq!(restored_revs, expected_revs);

        let region: RomRegion = serde_json::from_value(
            reg.dispatch(
                "rom_read_region",
                json!({"project_id": "proj-recover", "offset": 0x40, "len": 4}),
                &ctx,
            )
            .await
            .expect("read patched bytes after restart"),
        )
        .expect("region");
        assert_eq!(region.rev, 1);
        assert_eq!(region.bytes, vec![0xDE, 0xAD, 0xBE, 0xEF]);

        // Overflow, missing project/rev, same-rev diff, and tampered blob all fail closed.
        let overflow = reg
            .dispatch(
                "rom_read_region",
                json!({"project_id": "proj-recover", "offset": usize::MAX, "len": 1}),
                &ctx,
            )
            .await
            .expect_err("offset overflow must fail");
        assert_eq!(overflow.code(), "INVALID_PARAMS");

        let same_diff: RomDiff = serde_json::from_value(
            reg.dispatch(
                "rom_diff",
                json!({"project_id": "proj-recover", "from_rev": 1, "to_rev": 1}),
                &ctx,
            )
            .await
            .expect("same-rev diff"),
        )
        .expect("diff");
        assert!(same_diff.hunks.is_empty());

        let missing_rev = reg
            .dispatch(
                "rom_diff",
                json!({"project_id": "proj-recover", "from_rev": 0, "to_rev": 99}),
                &ctx,
            )
            .await
            .expect_err("missing rev must fail");
        assert_eq!(missing_rev.code(), "NOT_FOUND");

        // Tampering with a stored blob causes project_open to fail closed with zero events.
        let mut rx = ctx.events.subscribe();
        let blob_path = dir.0.join("blobs").join("sha256").join(&expected_head_sha);
        fs::write(&blob_path, b"corrupted").expect("corrupt blob");
        let corrupt = reg
            .dispatch("project_open", json!({"project_id": "proj-recover"}), &ctx)
            .await
            .expect_err("tampered blob must fail closed");
        assert_eq!(corrupt.code(), "INTERNAL");
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn rom_diff_enforces_hunk_and_byte_budgets_and_paginates() {
        let dir = TempDir::new("diff-bounds");
        let (reg, ctx) = build_runtime(&dir.0, Arc::new(AtomicI64::new(100)));

        // Build a 16 KiB valid GBA ROM so we can create multi-hunk and oversized-hunk diffs.
        let mut rom = build_homebrew_rom();
        rom.resize(16 * 1024, 0u8);
        let rom_path = dir.0.join("big_hb.gba");
        fs::write(&rom_path, &rom).expect("write rom");
        reg.dispatch(
            "project_import",
            json!({"id": "proj-diff", "rom_path": rom_path.to_string_lossy()}),
            &ctx,
        )
        .await
        .expect("import");

        // Reject caller budgets above the hard ceilings before loading blobs.
        let over_hunks = reg
            .dispatch(
                "rom_diff",
                json!({
                    "project_id": "proj-diff",
                    "from_rev": 0,
                    "to_rev": 0,
                    "max_hunks": MAX_DIFF_HUNKS + 1
                }),
                &ctx,
            )
            .await
            .expect_err("max_hunks > ceiling must fail");
        assert_eq!(over_hunks.code(), "INVALID_PARAMS");

        let over_bytes = reg
            .dispatch(
                "rom_diff",
                json!({
                    "project_id": "proj-diff",
                    "from_rev": 0,
                    "to_rev": 0,
                    "max_bytes": MAX_DIFF_BYTES + 1
                }),
                &ctx,
            )
            .await
            .expect_err("max_bytes > ceiling must fail");
        assert_eq!(over_bytes.code(), "INVALID_PARAMS");

        // Stage 3 disjoint hunks in rev 1 and paginate with max_hunks = 2.
        reg.dispatch(
            "changes_propose",
            json!({
                "id": "p-3hunks",
                "project_id": "proj-diff",
                "request_id": "r-3hunks",
                "expected_revision": 0,
                "what_changes": "Something in the test game changes",
                "patches": [
                    {"name": "Test part", "offset": 0x100, "bytes": [0x11, 0x22]},
                    {"name": "Test part", "offset": 0x200, "bytes": [0x33, 0x44]},
                    {"name": "Test part", "offset": 0x300, "bytes": [0x55, 0x66]}
                ]
            }),
            &ctx,
        )
        .await
        .expect("propose 3 hunks");
        reg.dispatch(
            "changes_commit",
            json!({"project_id": "proj-diff", "proposal_id": "p-3hunks"}),
            &ctx,
        )
        .await
        .expect("commit 3 hunks");

        let page1: RomDiff = serde_json::from_value(
            reg.dispatch(
                "rom_diff",
                json!({
                    "project_id": "proj-diff",
                    "from_rev": 0,
                    "to_rev": 1,
                    "max_hunks": 2
                }),
                &ctx,
            )
            .await
            .expect("page 1"),
        )
        .expect("parse page 1");
        assert_eq!(page1.total_hunks, 3);
        assert_eq!(page1.hunks.len(), 2);
        assert!(page1.truncated);
        assert_eq!(page1.next_offset, Some(0x300));

        let page2: RomDiff = serde_json::from_value(
            reg.dispatch(
                "rom_diff",
                json!({
                    "project_id": "proj-diff",
                    "from_rev": 0,
                    "to_rev": 1,
                    "start_offset": 0x300,
                    "max_hunks": 2
                }),
                &ctx,
            )
            .await
            .expect("page 2"),
        )
        .expect("parse page 2");
        assert_eq!(page2.total_hunks, 3);
        assert_eq!(page2.hunks.len(), 1);
        assert_eq!(page2.hunks[0].offset, 0x300);
        assert!(!page2.truncated);
        assert_eq!(page2.next_offset, None);

        // A 3000-byte contiguous edit (6000 base+new bytes > 4096) followed by a small edit
        // splits into bounded fragments and advances cleanly to the trailing hunk.
        reg.dispatch(
            "changes_propose",
            json!({
                "id": "p-huge",
                "project_id": "proj-diff",
                "request_id": "r-huge",
                "expected_revision": 1,
                "what_changes": "Something in the test game changes",
                "patches": [
                    {"name": "Test part", "offset": 0x1000, "bytes": vec![0xAAu8; 3000]},
                    {"name": "Test part", "offset": 0x2000, "bytes": [0xBE, 0xEF]}
                ]
            }),
            &ctx,
        )
        .await
        .expect("propose huge");
        reg.dispatch(
            "changes_commit",
            json!({"project_id": "proj-diff", "proposal_id": "p-huge"}),
            &ctx,
        )
        .await
        .expect("commit huge");

        let frag1: RomDiff = serde_json::from_value(
            reg.dispatch(
                "rom_diff",
                json!({"project_id": "proj-diff", "from_rev": 1, "to_rev": 2}),
                &ctx,
            )
            .await
            .expect("frag 1"),
        )
        .expect("parse frag 1");
        assert_eq!(frag1.total_hunks, 2);
        assert_eq!(frag1.hunks.len(), 1);
        assert_eq!(frag1.hunks[0].offset, 0x1000);
        assert_eq!(frag1.hunks[0].new_bytes.len(), 2048);
        assert!(frag1.truncated);
        assert_eq!(frag1.next_offset, Some(0x1800));

        let frag2: RomDiff = serde_json::from_value(
            reg.dispatch(
                "rom_diff",
                json!({
                    "project_id": "proj-diff",
                    "from_rev": 1,
                    "to_rev": 2,
                    "start_offset": 0x1800
                }),
                &ctx,
            )
            .await
            .expect("frag 2"),
        )
        .expect("parse frag 2");
        assert_eq!(frag2.total_hunks, 2);
        assert_eq!(frag2.hunks.len(), 2);
        assert_eq!(frag2.hunks[0].offset, 0x1800);
        assert_eq!(frag2.hunks[0].new_bytes.len(), 952);
        assert_eq!(frag2.hunks[1].offset, 0x2000);
        assert_eq!(frag2.hunks[1].new_bytes, vec![0xBE, 0xEF]);
        assert!(!frag2.truncated);
        assert_eq!(frag2.next_offset, None);
    }
}

#[cfg(test)]
#[path = "project_tests.rs"]
mod library_tests;
