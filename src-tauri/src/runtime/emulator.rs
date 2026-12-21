use std::path::PathBuf;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::ipc::Response;
use tauri::State;

use crate::emulator::service::{
    EmulatorService, InputOwner, RomImage, SaveStore, ScriptRequest, ServiceError, Takeover,
    KEY_MASK, MAX_SCRIPT_FRAMES, MAX_SCRIPT_STEPS, MAX_SCRIPT_TIMEOUT_MS, MAX_SCRIPT_WRAM_PROBES,
    MAX_STEP_FRAMES, MAX_WRAM_READ_BYTES, SAVE_STATE_SLOTS,
};
use crate::emulator::{GBA_HEIGHT, GBA_WIDTH};
use crate::persistence::battery_saves::{BatterySaveStore, StoredSave};
use crate::persistence::blobs::{replace_file, sha256_hex};
use crate::persistence::store::{PersistenceError, StoreResult};
use crate::runtime::events::StudioEventKind;
use crate::runtime::registry::{
    add, parse, to_json, CallerKind, CancelOnDrop, CommandContext, CommandRegistry, ErrorPayload,
    RiskLevel, RuntimeError,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReloadParams {
    project_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PauseParams {
    paused: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpeedParams {
    multiplier: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepParams {
    frames: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InputParams {
    keys: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InputOwnerParams {
    owner: InputOwner,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaptureParams {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WramParams {
    address: u32,
    len: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SlotParams {
    slot: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusParams {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RomExportParams {
    project_id: String,
    output_path: String,
    rev: Option<i64>,
}

pub fn register_emulator_commands(
    reg: &mut CommandRegistry,
    service: Arc<EmulatorService>,
) -> Result<(), RuntimeError> {
    let emu = Arc::clone(&service);
    add(
        reg,
        "emu_reload_latest",
        "Boot the project's head revision with its last in-game battery save; keeps pause and speed",
        RiskLevel::Control,
        schema(json!({"project_id": {"type": "string", "minLength": 1}})),
        move |p, c| {
            let emu = Arc::clone(&emu);
            async move {
                let r: ReloadParams = parse(p)?;
                let image = head_image(&c, r.project_id).await?;
                let takeover = player_takeover(&emu, RiskLevel::Control, &c);
                let load = move || {
                    let _takeover = takeover;
                    emu.load(image)
                };
                to_json(&blocking(load).await?)
            }
        },
    )?;
    add_service(
        reg,
        &service,
        "emu_pause",
        "Pause or resume the emulator",
        RiskLevel::Control,
        json!({"paused": {"type": "boolean"}}),
        |emu, r: PauseParams| to_json(&emu.set_paused(r.paused)),
    )?;
    add_service(
        reg,
        &service,
        "emu_set_speed",
        "Set emulation speed to 1x, 2x, or 4x",
        RiskLevel::Control,
        json!({"multiplier": {"type": "integer", "enum": [1, 2, 4]}}),
        |emu, r: SpeedParams| to_json(&emu.set_speed(r.multiplier)?),
    )?;
    let emu_step = Arc::clone(&service);
    add(
        reg,
        "emu_step_frames",
        "Pause, then advance an exact number of frames",
        RiskLevel::Control,
        schema(json!({"frames": {"type": "integer", "minimum": 1, "maximum": MAX_STEP_FRAMES}})),
        move |p, c| {
            let emu = Arc::clone(&emu_step);
            let emu_check = Arc::clone(&emu_step);
            async move {
                let r: StepParams = parse(p)?;
                let agent_id = agent_source_id(&c.caller).map(str::to_owned);
                let is_agent = agent_id.is_some();
                let takeover = player_takeover(&emu, RiskLevel::Control, &c);
                let status = blocking(move || {
                    let _takeover = takeover;
                    if is_agent && emu.input_owner() != InputOwner::Agent {
                        return Err(ServiceError::HumanTakeover);
                    }
                    emu.step_frames(r.frames)
                })
                .await?;
                if let Some(client_id) = agent_id {
                    if emu_check.input_owner() == InputOwner::Agent {
                        c.events.publish(
                            status.project_id.clone().unwrap_or_default(),
                            StudioEventKind::EmuInput,
                            json!({
                                "keys": status.keys,
                                "source": "agent",
                                "client_id": client_id,
                                "frame": status.frame,
                                "frames": r.frames,
                            }),
                        );
                    }
                }
                to_json(&status)
            }
        },
    )?;
    let emu_input = Arc::clone(&service);
    add(
        reg,
        "emu_input",
        "Hold exactly these buttons until the next emu_input. Bit mask: A=1, B=2, Select=4, \
         Start=8, Right=16, Left=32, Up=64, Down=128, R=256, L=512; 0 releases all",
        RiskLevel::Control,
        schema(json!({"keys": {"type": "integer", "minimum": 0, "maximum": KEY_MASK}})),
        move |p, c| {
            let emu = Arc::clone(&emu_input);
            let emu_check = Arc::clone(&emu_input);
            async move {
                let r: InputParams = parse(p)?;
                let agent_id = agent_source_id(&c.caller).map(str::to_owned);
                let is_agent = agent_id.is_some();
                let takeover = player_takeover(&emu, RiskLevel::Control, &c);
                let status = blocking(move || {
                    let _takeover = takeover;
                    if is_agent {
                        emu.agent_set_keys(r.keys)
                    } else {
                        emu.set_keys(r.keys)
                    }
                })
                .await?;
                if let Some(client_id) = agent_id {
                    if emu_check.input_owner() == InputOwner::Agent {
                        c.events.publish(
                            status.project_id.clone().unwrap_or_default(),
                            StudioEventKind::EmuInput,
                            json!({
                                "keys": status.keys,
                                "source": "agent",
                                "client_id": client_id,
                                "frame": status.frame,
                            }),
                        );
                    }
                }
                to_json(&status)
            }
        },
    )?;
    let emu_lease = Arc::clone(&service);
    add(
        reg,
        "emu_set_input_owner",
        "UI-only handoff of the emulator input lease between human and agent",
        RiskLevel::CommitMutation,
        schema(json!({"owner": {"type": "string", "enum": ["human", "agent"]}})),
        move |p, c| {
            let emu = Arc::clone(&emu_lease);
            async move {
                let r: InputOwnerParams = parse(p)?;
                let (prev, project_id) = blocking(move || {
                    let prev = emu.set_input_owner(r.owner);
                    Ok::<_, ServiceError>((prev, emu.status().project_id))
                })
                .await?;
                if prev != r.owner {
                    c.events.publish(
                        project_id.unwrap_or_default(),
                        StudioEventKind::EmuTakeover,
                        json!({
                            "owner": r.owner,
                            "previous_owner": prev,
                        }),
                    );
                }
                Ok(json!({ "owner": r.owner, "previous_owner": prev }))
            }
        },
    )?;
    add_service(
        reg,
        &service,
        "emu_save_state",
        "Save the machine state to an in-memory slot tagged with the loaded ROM and core version",
        RiskLevel::Control,
        slot_schema(),
        |emu, r: SlotParams| to_json(&emu.save_state(r.slot)?),
    )?;
    add_service(
        reg,
        &service,
        "emu_load_state",
        "Load a save-state slot; fails with STATE_INCOMPATIBLE if the ROM or core has changed",
        RiskLevel::Control,
        slot_schema(),
        |emu, r: SlotParams| to_json(&emu.load_state(r.slot)?),
    )?;
    add_service(
        reg,
        &service,
        "emu_capture_frame",
        "Describe the latest frame and emulator status; pixels are served only as binary",
        RiskLevel::ReadOnly,
        json!({}),
        |emu, _: CaptureParams| {
            let (status, rgba) = emu.frame()?;
            Ok(json!({
                "status": to_json(&status)?,
                "width": GBA_WIDTH,
                "height": GBA_HEIGHT,
                "frame_bytes": rgba.len(),
                "frame_sha256": format!("{:x}", Sha256::digest(&rgba)),
            }))
        },
    )?;
    add_service(
        reg,
        &service,
        "emu_read_wram",
        "Read a bounded byte range from EWRAM (0x02000000) or IWRAM (0x03000000)",
        RiskLevel::ReadOnly,
        json!({
            "address": {"type": "integer", "minimum": 0x0200_0000, "maximum": 0x0300_7FFF},
            "len": {"type": "integer", "minimum": 1, "maximum": MAX_WRAM_READ_BYTES}
        }),
        |emu, r: WramParams| {
            let bytes = emu.read_wram(r.address, r.len)?;
            Ok(json!({"address": r.address, "bytes": bytes}))
        },
    )?;
    let emu_status = Arc::clone(&service);
    add(
        reg,
        "emu_status",
        "Return emulator playback state, frame count, loaded ROM SHA-256, staleness vs head, speed, and takeover owner",
        RiskLevel::ReadOnly,
        schema(json!({})),
        move |p, c| {
            let emu = Arc::clone(&emu_status);
            async move {
                let _: StatusParams = parse(p)?;
                let (status, takeover_owner, input_owner) = blocking(move || {
                    Ok::<_, ServiceError>((emu.status(), emu.takeover_owner(), emu.input_owner()))
                })
                .await?;
                let is_stale_vs_head =
                    check_stale_vs_head(&c, status.project_id.as_deref(), status.loaded_artifact_sha256.as_deref()).await?;
                let state = if status.loaded_artifact_sha256.is_none() {
                    "stopped"
                } else if status.paused {
                    "paused"
                } else {
                    "running"
                };
                Ok(json!({
                    "state": state,
                    "frame_count": status.frame,
                    "loaded_artifact_sha256": status.loaded_artifact_sha256,
                    "is_stale_vs_head": is_stale_vs_head,
                    "speed_multiplier": status.speed,
                    "takeover_owner": takeover_owner,
                    "input_owner": input_owner,
                    "project_id": status.project_id,
                    "loaded_rev": status.loaded_rev,
                    "core_version": status.core_version,
                    "paused": status.paused,
                    "keys": status.keys,
                    "save_problem": status.save_problem,
                }))
            }
        },
    )?;
    add(
        reg,
        "emu_run_script",
        "Run a bounded input sequence from the player's current spot, with optional WRAM and \
         frame-SHA assertions. The game and its battery save are then put back, so scripts cannot \
         build on each other; assert or probe everything you need in this call. Fails with \
         TAKEOVER_ACTIVE if the player uses the controls",
        RiskLevel::Control,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["steps"],
            "properties": {
                "steps": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_SCRIPT_STEPS,
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["keys", "frames"],
                        "properties": {
                            "keys": {"type": "integer", "minimum": 0, "maximum": KEY_MASK},
                            "frames": {"type": "integer", "minimum": 1, "maximum": MAX_SCRIPT_FRAMES}
                        }
                    }
                },
                "wram_probes": {
                    "type": "array",
                    "maxItems": MAX_SCRIPT_WRAM_PROBES,
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["addr", "len"],
                        "properties": {
                            "addr": {"type": "integer", "minimum": 0x0200_0000, "maximum": 0x0300_7FFF},
                            "len": {"type": "integer", "minimum": 1, "maximum": MAX_WRAM_READ_BYTES},
                            "expected_hex": {"type": "string"}
                        }
                    }
                },
                "expected_frame_sha256": {"type": "string", "minLength": 64, "maxLength": 64},
                "timeout_ms": {"type": "integer", "minimum": 1, "maximum": MAX_SCRIPT_TIMEOUT_MS}
            }
        }),
        {
            let emu = Arc::clone(&service);
            move |p, _| {
                let emu = Arc::clone(&emu);
                async move {
                    let req: ScriptRequest = parse(p)?;
                    let call = CancelOnDrop::default();
                    let cancel = Arc::clone(&call.0);
                    to_json(&blocking(move || emu.run_script(req, &cancel)).await?)
                }
            }
        },
    )?;
    add(
        reg,
        "rom_export",
        "UI-only verified export of a committed revision to an absolute .gba path",
        RiskLevel::CommitMutation,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "output_path"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "output_path": {"type": "string", "minLength": 1},
                "rev": {"type": "integer", "minimum": 0}
            }
        }),
        |p, c| async move {
            let r: RomExportParams = parse(p)?;
            if r.project_id.trim().is_empty() || r.output_path.trim().is_empty() {
                return Err(RuntimeError::InvalidParams(
                    "project_id and output_path must be non-empty".into(),
                ));
            }
            let out_path = PathBuf::from(&r.output_path);
            let is_gba = out_path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("gba"));
            if !out_path.is_absolute() || !is_gba {
                return Err(RuntimeError::InvalidParams(
                    "output_path must be an absolute .gba path".into(),
                ));
            }
            let (parent, file_name) = match (out_path.parent(), out_path.file_name()) {
                (Some(parent), Some(name)) if parent.is_dir() => {
                    (parent.to_path_buf(), name.to_string_lossy().into_owned())
                }
                _ => {
                    return Err(RuntimeError::InvalidParams(
                        "output_path parent directory must exist".into(),
                    ));
                }
            };
            let (rev, bytes) = c.writer.read_revision_blob(&r.project_id, r.rev).await?;
            let sha256 = sha256_hex(&bytes);
            let size = bytes.len();
            tokio::task::spawn_blocking(move || replace_file(&parent, &file_name, &bytes))
                .await
                .map_err(|e| RuntimeError::Internal(format!("export task failed: {e}")))?
                .map_err(|e| RuntimeError::Internal(format!("export write failed: {e}")))?;
            Ok(json!({
                "project_id": r.project_id,
                "rev": rev,
                "sha256": sha256,
                "output_path": r.output_path,
                "size": size,
            }))
        },
    )
}

async fn check_stale_vs_head(
    c: &CommandContext,
    project_id: Option<&str>,
    loaded_sha: Option<&str>,
) -> Result<bool, RuntimeError> {
    let (Some(project_id), Some(loaded_sha)) = (project_id, loaded_sha) else {
        return Ok(false);
    };
    match c.writer.list_revisions(project_id).await {
        Ok(revs) => Ok(revs
            .iter()
            .max_by_key(|r| r.rev)
            .is_some_and(|r| r.blob_sha256 != loaded_sha)),
        Err(RuntimeError::Persistence(PersistenceError::NotFound)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Latest frame as raw 240x160 RGBA bytes (ADR-0004: never JSON).
#[tauri::command]
pub async fn emu_frame(service: State<'_, Arc<EmulatorService>>) -> Result<Response, ErrorPayload> {
    latest_frame(Arc::clone(&service))
        .await
        .map_err(|e| e.to_payload())
}

async fn latest_frame(emu: Arc<EmulatorService>) -> Result<Response, RuntimeError> {
    let (_, rgba) = blocking(move || emu.frame()).await?;
    Ok(Response::new(rgba))
}

async fn head_image(c: &CommandContext, project_id: String) -> Result<RomImage, RuntimeError> {
    let (rev, bytes) = c.writer.read_revision_blob(&project_id, None).await?;
    // Revisions are append-only, so this row still describes the bytes just read.
    let artifact_sha256 = c
        .writer
        .list_revisions(&project_id)
        .await?
        .into_iter()
        .find(|r| r.rev == rev)
        .map(|r| r.blob_sha256)
        .ok_or_else(|| RuntimeError::Internal(format!("revision {rev} disappeared")))?;
    Ok(RomImage {
        project_id,
        rev,
        artifact_sha256,
        bytes,
    })
}

/// Emulator calls wait for the running frame, so keep them off the async workers.
async fn blocking<T: Send + 'static, E: Into<RuntimeError> + Send + 'static>(
    f: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> Result<T, RuntimeError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| RuntimeError::Internal(format!("emulator task failed: {e}")))?
        .map_err(Into::into)
}

fn add_service<P: for<'de> Deserialize<'de> + Send + 'static>(
    reg: &mut CommandRegistry,
    service: &Arc<EmulatorService>,
    name: &str,
    desc: &str,
    risk: RiskLevel,
    properties: Value,
    f: fn(&EmulatorService, P) -> Result<Value, RuntimeError>,
) -> Result<(), RuntimeError> {
    let service = Arc::clone(service);
    add(reg, name, desc, risk, schema(properties), move |p, c| {
        let emu = Arc::clone(&service);
        async move {
            let params: P = parse(p)?;
            let takeover = player_takeover(&emu, risk, &c);
            blocking(move || {
                let _takeover = takeover;
                f(&emu, params)
            })
            .await
        }
    })
}

/// The player's own controls stop a script; the pane's constant status reads must not.
fn player_takeover(emu: &EmulatorService, risk: RiskLevel, c: &CommandContext) -> Option<Takeover> {
    (risk == RiskLevel::Control && c.caller == CallerKind::Ui).then(|| emu.take_over())
}

fn agent_source_id(caller: &CallerKind) -> Option<&str> {
    match caller {
        CallerKind::Ui => None,
        CallerKind::McpAgent { client_id } => Some(client_id.as_str()),
        CallerKind::EmbeddedAgent { provider } => Some(provider.as_str()),
    }
}

fn slot_schema() -> Value {
    json!({"slot": {"type": "integer", "minimum": 0, "maximum": SAVE_STATE_SLOTS - 1}})
}

/// Every emulator parameter is required.
fn schema(properties: Value) -> Value {
    let required: Vec<&String> = properties
        .as_object()
        .into_iter()
        .flat_map(|p| p.keys())
        .collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": required,
        "properties": properties
    })
}

impl SaveStore for BatterySaveStore {
    fn read(&self, project_id: &str) -> StoreResult<StoredSave> {
        BatterySaveStore::read(self, project_id)
    }

    fn write(&self, project_id: &str, save: &[u8]) -> StoreResult<()> {
        BatterySaveStore::write(self, project_id, save)
    }
}

impl From<ServiceError> for RuntimeError {
    fn from(err: ServiceError) -> Self {
        Self::Emulator(err)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use std::sync::RwLock;
    use std::time::{Duration, Instant};

    use tauri::ipc::{InvokeResponseBody, IpcResponse};

    use super::*;
    use crate::emulator::test_rom::{build_battery_rom, EWRAM, SAVED_BYTE, UNUSED_OFFSET};
    use crate::emulator::{FRAME_RGBA_BYTES, GBA_KEY_A};
    use crate::homebrew_fixture::rom_sha256_hex;
    use crate::mcp::gateway::McpGateway;
    use crate::persistence::store::ProjectStore;
    use crate::runtime::events::EventBus;
    use crate::runtime::registry::register_core_commands;
    use crate::runtime::writer::ProjectWriter;

    struct Harness {
        dir: PathBuf,
        service: Arc<EmulatorService>,
        reg: Arc<CommandRegistry>,
        ctx: CommandContext,
        rom: Vec<u8>,
    }

    impl Harness {
        async fn new(label: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("cartridge-emu-{label}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let events = EventBus::default();
            let store = ProjectStore::open(&dir).expect("open store");
            let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
            let rom = build_battery_rom(b"CHB0");
            writer
                .create_project("p1", "Battery", &rom)
                .await
                .expect("create project");
            let mut reg = CommandRegistry::new();
            register_core_commands(&mut reg).expect("core commands");
            let service = open_service(&dir);
            register_emulator_commands(&mut reg, Arc::clone(&service)).expect("emulator commands");
            Self {
                dir,
                service,
                reg: Arc::new(reg),
                ctx: CommandContext {
                    caller: CallerKind::Ui,
                    active_capabilities: BTreeSet::new(),
                    writer,
                    events,
                },
                rom,
            }
        }

        async fn call(&self, name: &str, params: Value) -> Value {
            self.reg
                .dispatch(name, params, &self.ctx)
                .await
                .unwrap_or_else(|e| panic!("{name}: {e}"))
        }

        /// Replaces the emulator service, as an app restart on the same data folder does.
        fn restart(&mut self) {
            let mut reg = CommandRegistry::new();
            self.service = open_service(&self.dir);
            register_emulator_commands(&mut reg, Arc::clone(&self.service)).expect("commands");
            self.reg = Arc::new(reg);
        }

        /// Boots the project's head and returns its status and the save byte the game found.
        async fn boot(&self) -> (Value, Value) {
            self.call("emu_pause", json!({"paused": true})).await;
            let status = self
                .call("emu_reload_latest", json!({"project_id": "p1"}))
                .await;
            self.call("emu_step_frames", json!({"frames": 2})).await;
            let ram = self
                .call("emu_read_wram", json!({"address": EWRAM, "len": 1}))
                .await;
            (status, ram["bytes"][0].clone())
        }

        async fn error_code(&self, name: &str, params: Value) -> &'static str {
            self.reg
                .dispatch(name, params, &self.ctx)
                .await
                .expect_err(name)
                .code()
        }

        /// Commits a one-byte edit and returns the new head ROM's SHA-256.
        async fn commit_edit(&mut self) -> String {
            self.rom[UNUSED_OFFSET] ^= 1;
            self.call(
                "changes_propose",
                json!({
                    "id": "edit", "project_id": "p1", "request_id": "edit",
                    "expected_revision": 0,
                    "patches": [{"offset": UNUSED_OFFSET, "bytes": [self.rom[UNUSED_OFFSET]]}]
                }),
            )
            .await;
            self.call(
                "changes_commit",
                json!({"project_id": "p1", "proposal_id": "edit"}),
            )
            .await;
            rom_sha256_hex(&self.rom)
        }
    }

    fn open_service(dir: &Path) -> Arc<EmulatorService> {
        let saves = BatterySaveStore::open(dir).expect("open battery saves");
        Arc::new(EmulatorService::spawn(Arc::new(saves)).expect("spawn service"))
    }

    impl Drop for Harness {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[tokio::test]
    async fn reload_latest_follows_head_and_controls_round_trip() {
        let mut h = Harness::new("controls").await;
        assert_eq!(
            h.error_code("emu_capture_frame", json!({})).await,
            "EMULATOR_NOT_LOADED"
        );
        assert_eq!(
            h.error_code("emu_reload_latest", json!({"project_id": "nope"}))
                .await,
            "NOT_FOUND"
        );

        h.call("emu_pause", json!({"paused": true})).await;
        let status = h
            .call("emu_reload_latest", json!({"project_id": "p1"}))
            .await;
        assert_eq!(status["loaded_artifact_sha256"], rom_sha256_hex(&h.rom));
        assert_eq!(status["loaded_rev"], 0);

        let head = h.commit_edit().await;
        let status = h
            .call("emu_reload_latest", json!({"project_id": "p1"}))
            .await;
        assert_eq!(status["loaded_artifact_sha256"], head);
        assert_eq!(status["loaded_rev"], 1);

        h.call("emu_set_speed", json!({"multiplier": 4})).await;
        h.call("emu_input", json!({"keys": GBA_KEY_A})).await;
        let status = h.call("emu_step_frames", json!({"frames": 3})).await;
        assert_eq!(
            status,
            json!({
                "project_id": "p1", "loaded_rev": 1, "loaded_artifact_sha256": head,
                "core_version": status["core_version"], "frame": 3,
                "paused": true, "speed": 4, "keys": GBA_KEY_A, "save_problem": null
            })
        );

        // The JSON capture identifies the frame; its pixels travel only over the binary command.
        let capture = h.call("emu_capture_frame", json!({})).await;
        assert_eq!(capture["frame_bytes"], FRAME_RGBA_BYTES);
        assert!(capture.to_string().len() < 1024);
        let body = latest_frame(Arc::clone(&h.service))
            .await
            .expect("frame response")
            .body()
            .expect("response body");
        let InvokeResponseBody::Raw(rgba) = body else {
            panic!("frame must not be JSON");
        };
        assert_eq!(rgba.len(), FRAME_RGBA_BYTES);
        assert_eq!(
            capture["frame_sha256"],
            format!("{:x}", Sha256::digest(&rgba))
        );

        let ram = h
            .call("emu_read_wram", json!({"address": EWRAM, "len": 8}))
            .await;
        assert_eq!(ram["address"], EWRAM);
        assert_eq!(ram["bytes"].as_array().map(Vec::len), Some(8));
        assert_eq!(ram["bytes"][0], 0xFF);
    }

    #[tokio::test]
    async fn battery_save_survives_a_restart_and_a_damaged_file_boots_blank() {
        let mut h = Harness::new("battery").await;
        assert_eq!(h.boot().await.1, 0xFF);
        h.call("emu_input", json!({"keys": GBA_KEY_A})).await;
        h.call("emu_step_frames", json!({"frames": 5})).await;
        h.service.flush_battery_save().expect("app exit");

        h.commit_edit().await;
        h.restart();
        let (status, save) = h.boot().await;
        assert_eq!(
            (&status["loaded_rev"], save),
            (&json!(1), json!(SAVED_BYTE))
        );
        assert_eq!(status["save_problem"], Value::Null);

        let saves = h.dir.join("battery-saves");
        let file = std::fs::read_dir(&saves)
            .expect("saves")
            .next()
            .expect("one save")
            .expect("entry")
            .path();
        let mut bytes = std::fs::read(&file).expect("read save");
        bytes.truncate(1000);
        std::fs::write(&file, bytes).expect("damage save");
        h.restart();
        let (status, save) = h.boot().await;
        assert_eq!(status["save_problem"], "damaged_file_set_aside");
        assert_eq!(save, 0xFF);
    }

    #[tokio::test]
    async fn agents_get_state_incompatible_as_a_recoverable_tool_error() {
        let mut h = Harness::new("state").await;
        h.call("emu_reload_latest", json!({"project_id": "p1"}))
            .await;
        let saved = h.call("emu_save_state", json!({"slot": 1})).await;
        assert_eq!(saved["artifact_sha256"], rom_sha256_hex(&h.rom));
        h.call("emu_load_state", json!({"slot": 1})).await;

        h.commit_edit().await;
        h.call("emu_reload_latest", json!({"project_id": "p1"}))
            .await;
        assert_eq!(
            h.error_code("emu_load_state", json!({"slot": 1})).await,
            "STATE_INCOMPATIBLE"
        );

        let gateway = McpGateway::new(
            Arc::clone(&h.reg),
            h.ctx.writer.clone(),
            h.ctx.events.clone(),
            Arc::new(RwLock::new(BTreeSet::new())),
            Duration::from_secs(30),
        );
        let request = serde_json::from_value(json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "emu_load_state", "arguments": {"slot": 1}}
        }))
        .expect("request");
        let response = gateway
            .handle_request(request, "agent".into())
            .await
            .expect("response");
        let result = serde_json::to_value(response).expect("json")["result"].take();
        assert_eq!(result["isError"], true, "{result}");
        assert!(result.to_string().contains("STATE_INCOMPATIBLE"));
    }

    #[tokio::test]
    async fn emu_status_reports_state_staleness_and_takeover() {
        let mut h = Harness::new("status").await;
        let stopped = h.call("emu_status", json!({})).await;
        assert_eq!(stopped["state"], "stopped");
        assert_eq!(stopped["frame_count"], 0);
        assert_eq!(stopped["loaded_artifact_sha256"], Value::Null);
        assert_eq!(stopped["is_stale_vs_head"], false);
        assert_eq!(stopped["speed_multiplier"], 1);
        assert_eq!(stopped["takeover_owner"], Value::Null);

        h.call("emu_pause", json!({"paused": true})).await;
        h.call("emu_reload_latest", json!({"project_id": "p1"}))
            .await;
        let paused = h.call("emu_status", json!({})).await;
        assert_eq!(paused["state"], "paused");
        assert_eq!(paused["loaded_artifact_sha256"], rom_sha256_hex(&h.rom));
        assert_eq!(paused["is_stale_vs_head"], false);

        h.call("emu_pause", json!({"paused": false})).await;
        assert_eq!(h.call("emu_status", json!({})).await["state"], "running");

        h.call("emu_pause", json!({"paused": true})).await;
        h.commit_edit().await;
        assert_eq!(
            h.call("emu_status", json!({})).await["is_stale_vs_head"],
            true
        );

        let _takeover = h.service.take_over();
        assert_eq!(
            h.call("emu_status", json!({})).await["takeover_owner"],
            "human"
        );
    }

    #[tokio::test]
    async fn emu_run_script_executes_and_reports_over_mcp() {
        let h = Harness::new("script").await;
        h.call("emu_pause", json!({"paused": true})).await;
        h.call("emu_reload_latest", json!({"project_id": "p1"}))
            .await;
        let gateway = McpGateway::new(
            Arc::clone(&h.reg),
            h.ctx.writer.clone(),
            h.ctx.events.clone(),
            Arc::new(RwLock::new(BTreeSet::new())),
            Duration::from_secs(30),
        );
        let request = serde_json::from_value(json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {
                "name": "emu_run_script",
                "arguments": {
                    "steps": [{"keys": GBA_KEY_A, "frames": 5}],
                    "wram_probes": [{
                        "addr": EWRAM,
                        "len": 1,
                        "expected_hex": "ff"
                    }]
                }
            }
        }))
        .expect("request");
        let response = gateway
            .handle_request(request, "agent".into())
            .await
            .expect("response");
        let result = serde_json::to_value(response).expect("json")["result"].take();
        assert_ne!(result["isError"], true, "{result}");
        let body: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().expect("text"))
                .expect("script json");
        assert_eq!(body["passed"], true);
        assert_eq!(body["frames_executed"], 5);
        assert_eq!(body["wram_results"][0]["passed"], true);
    }

    impl Harness {
        fn agent(&self) -> CommandContext {
            CommandContext {
                caller: CallerKind::McpAgent {
                    client_id: "agent".into(),
                },
                ..self.ctx.clone()
            }
        }

        async fn agent_script(&self, frames: u32) -> Result<Value, RuntimeError> {
            let params = json!({"steps": [{"keys": 0, "frames": frames}], "timeout_ms": 30_000});
            self.reg
                .dispatch("emu_run_script", params, &self.agent())
                .await
        }

        /// Runs an agent's script while `caller` repeats `command` until the script ends.
        async fn script_during(
            &self,
            frames: u32,
            command: &str,
            params: Value,
            caller: &CommandContext,
        ) -> Result<Value, RuntimeError> {
            // The last case's command can still be in flight, and would refuse this script.
            while self.service.takeover_owner().is_some() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            let script = self.agent_script(frames);
            tokio::pin!(script);
            loop {
                tokio::select! {
                    biased;
                    ended = &mut script => return ended,
                    other = self.reg.dispatch(command, params.clone(), caller) => {
                        other.expect(command);
                    }
                }
            }
        }
    }

    #[tokio::test]
    async fn only_the_players_own_controls_interrupt_a_script() {
        let h = Harness::new("interrupt").await;
        h.boot().await;
        for (command, params) in [
            ("emu_pause", json!({"paused": true})),
            ("emu_input", json!({"keys": GBA_KEY_A})),
            ("emu_reload_latest", json!({"project_id": "p1"})),
        ] {
            let err = h
                .script_during(MAX_SCRIPT_FRAMES, command, params, &h.ctx)
                .await
                .expect_err(command);
            assert_eq!(err.code(), "TAKEOVER_ACTIVE", "{command}");
        }

        // The pane polls the picture all the time, and an agent is not the player.
        h.script_during(60, "emu_capture_frame", json!({}), &h.ctx)
            .await
            .expect("status poll");
        h.script_during(60, "emu_pause", json!({"paused": true}), &h.agent())
            .await
            .expect("agent command");
    }

    #[tokio::test]
    async fn dropping_the_call_stops_its_script() {
        let h = Harness::new("drop").await;
        h.boot().await;
        let started = Instant::now();
        h.agent_script(MAX_SCRIPT_FRAMES)
            .await
            .expect("full script");
        let full = started.elapsed();

        let dropped = tokio::time::timeout(full / 10, h.agent_script(MAX_SCRIPT_FRAMES)).await;
        assert!(dropped.is_err(), "script ended before the call was dropped");
        let waiting = Instant::now();
        h.call("emu_capture_frame", json!({})).await;
        assert!(waiting.elapsed() < full / 2, "{:?}", waiting.elapsed());
    }

    #[tokio::test]
    async fn rom_export_writes_verified_gba_and_blocks_mcp() {
        let mut h = Harness::new("export").await;
        let base_sha = rom_sha256_hex(&h.rom);
        let base_blob = h.dir.join("blobs").join("sha256").join(&base_sha);
        let before_blob = std::fs::read(&base_blob).expect("base blob");

        let out_gba = h.dir.join("exported.gba");
        let mcp_ctx = CommandContext {
            caller: CallerKind::McpAgent {
                client_id: "agent".into(),
            },
            ..h.ctx.clone()
        };
        let err = h
            .reg
            .dispatch(
                "rom_export",
                json!({"project_id": "p1", "output_path": out_gba.to_string_lossy()}),
                &mcp_ctx,
            )
            .await
            .expect_err("mcp blocked");
        assert_eq!(err.code(), "LOCAL_APPROVAL_REQUIRED");

        assert_eq!(
            h.error_code(
                "rom_export",
                json!({"project_id": "p1", "output_path": "relative.gba"}),
            )
            .await,
            "INVALID_PARAMS"
        );
        assert_eq!(
            h.error_code(
                "rom_export",
                json!({"project_id": "p1", "output_path": h.dir.join("bad.bin").to_string_lossy()}),
            )
            .await,
            "INVALID_PARAMS"
        );

        let head_sha = h.commit_edit().await;
        let exported = h
            .call(
                "rom_export",
                json!({
                    "project_id": "p1",
                    "output_path": out_gba.to_string_lossy(),
                    "rev": 1
                }),
            )
            .await;
        assert_eq!(exported["sha256"], head_sha);
        assert_eq!(exported["rev"], 1);
        let written = std::fs::read(&out_gba).expect("exported file");
        assert_eq!(rom_sha256_hex(&written), head_sha);
        assert_eq!(
            std::fs::read(&base_blob).expect("base blob intact"),
            before_blob
        );
    }
}

#[cfg(test)]
mod takeover {
    use std::collections::BTreeSet;
    use std::sync::{Arc, RwLock};
    use std::time::Duration;

    use serde_json::{json, Value};

    use super::*;
    use crate::emulator::service::{EmulatorService, InputOwner};
    use crate::emulator::test_rom::build_battery_rom;
    use crate::emulator::{GBA_KEY_A, GBA_KEY_START, GBA_KEY_UP};
    use crate::mcp::gateway::McpGateway;
    use crate::persistence::store::ProjectStore;
    use crate::runtime::events::{EventBus, StudioEventKind};
    use crate::runtime::registry::{register_core_commands, CallerKind, CommandContext};
    use crate::runtime::writer::ProjectWriter;

    async fn setup(label: &str) -> (Arc<EmulatorService>, Arc<CommandRegistry>, CommandContext) {
        let dir = std::env::temp_dir().join(format!(
            "cartridge-emu-takeover-{label}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let events = EventBus::default();
        let store = ProjectStore::open(&dir).expect("open store");
        let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
        let rom = build_battery_rom(b"CHB0");
        writer
            .create_project("p1", "Battery", &rom)
            .await
            .expect("create project");
        let mut reg = CommandRegistry::new();
        register_core_commands(&mut reg).expect("core commands");
        let saves = BatterySaveStore::open(&dir).expect("saves");
        let service = Arc::new(EmulatorService::spawn(Arc::new(saves)).expect("spawn service"));
        register_emulator_commands(&mut reg, Arc::clone(&service)).expect("emu commands");
        let ctx = CommandContext {
            caller: CallerKind::Ui,
            active_capabilities: BTreeSet::new(),
            writer,
            events,
        };
        reg.dispatch("emu_pause", json!({"paused": true}), &ctx)
            .await
            .expect("pause");
        reg.dispatch("emu_reload_latest", json!({"project_id": "p1"}), &ctx)
            .await
            .expect("reload");
        (service, Arc::new(reg), ctx)
    }

    fn agent_ctx(ui: &CommandContext) -> CommandContext {
        CommandContext {
            caller: CallerKind::McpAgent {
                client_id: "test-mcp".into(),
            },
            ..ui.clone()
        }
    }

    #[tokio::test]
    async fn agent_input_emits_event_and_rejects_after_human_takeover() {
        let (service, reg, ui) = setup("input-lease").await;
        let agent = agent_ctx(&ui);
        let mut rx = ui.events.subscribe();

        // Defaults to human-owned (fail closed): agent input is rejected.
        assert_eq!(service.input_owner(), InputOwner::Human);
        let err = reg
            .dispatch("emu_input", json!({"keys": GBA_KEY_A}), &agent)
            .await
            .expect_err("human owns lease");
        assert_eq!(err.code(), "HUMAN_TAKEOVER");

        // Handing lease to agent emits emu.takeover and allows emu_input / emu_step_frames.
        reg.dispatch("emu_set_input_owner", json!({"owner": "agent"}), &ui)
            .await
            .expect("grant agent");
        let ev = rx.recv().await.expect("takeover event");
        assert_eq!(ev.kind, StudioEventKind::EmuTakeover);
        assert_eq!(ev.payload["owner"], "agent");

        // MCP agents cannot grant themselves the lease.
        let denied = reg
            .dispatch("emu_set_input_owner", json!({"owner": "agent"}), &agent)
            .await
            .expect_err("agent cannot take lease");
        assert_eq!(denied.code(), "LOCAL_APPROVAL_REQUIRED");

        let keys = GBA_KEY_A | GBA_KEY_UP | GBA_KEY_START;
        reg.dispatch("emu_input", json!({"keys": keys}), &agent)
            .await
            .expect("agent input");
        let ev = rx.recv().await.expect("emu.input");
        assert_eq!(ev.kind, StudioEventKind::EmuInput);
        assert_eq!(ev.payload["keys"], keys);
        assert_eq!(ev.payload["source"], "agent");

        reg.dispatch("emu_step_frames", json!({"frames": 2}), &agent)
            .await
            .expect("agent step");
        let ev = rx.recv().await.expect("step emu.input");
        assert_eq!(ev.kind, StudioEventKind::EmuInput);
        assert_eq!(ev.payload["keys"], keys);
        assert_eq!(ev.payload["frames"], 2);

        // Instant human takeover revokes lease, clears held keys, and emits emu.takeover.
        reg.dispatch("emu_set_input_owner", json!({"owner": "human"}), &ui)
            .await
            .expect("revoke");
        let ev = rx.recv().await.expect("revoke event");
        assert_eq!(ev.kind, StudioEventKind::EmuTakeover);
        assert_eq!(ev.payload["owner"], "human");
        assert_eq!(service.status().keys, 0);

        let rejected = reg
            .dispatch("emu_input", json!({"keys": GBA_KEY_A}), &agent)
            .await
            .expect_err("rejected after takeover");
        assert_eq!(rejected.code(), "HUMAN_TAKEOVER");
    }

    #[tokio::test]
    async fn stop_agent_cancels_in_flight_mcp_without_corrupting_revisions() {
        let (_service, reg, ui) = setup("cancel-mcp").await;
        let rev_before = ui
            .writer
            .list_revisions("p1")
            .await
            .expect("revs before")
            .len();
        let gateway = McpGateway::new(
            Arc::clone(&reg),
            ui.writer.clone(),
            ui.events.clone(),
            Arc::new(RwLock::new(BTreeSet::new())),
            Duration::from_secs(30),
        );
        let req = serde_json::from_value(json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "tools/call",
            "params": {
                "name": "emu_run_script",
                "arguments": {
                    "steps": [{"keys": 0, "frames": 3600}],
                    "timeout_ms": 30000
                }
            }
        }))
        .expect("request");
        let gw = gateway.clone();
        let call = tokio::spawn(async move { gw.handle_request(req, "agent".into()).await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        gateway.cancel_in_flight();
        let resp = tokio::time::timeout(Duration::from_secs(2), call)
            .await
            .expect("cancelled promptly")
            .expect("join")
            .expect("response");
        let val: Value = serde_json::to_value(resp).expect("json");
        assert!(
            val.get("error").is_some(),
            "expected cancelled error: {val}"
        );
        let rev_after = ui
            .writer
            .list_revisions("p1")
            .await
            .expect("revs after")
            .len();
        assert_eq!(rev_before, rev_after);
    }
}
