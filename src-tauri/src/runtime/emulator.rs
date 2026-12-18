use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::ipc::Response;
use tauri::State;

use crate::emulator::service::{
    EmulatorService, RomImage, SaveStore, ServiceError, KEY_MASK, MAX_STEP_FRAMES,
    MAX_WRAM_READ_BYTES, SAVE_STATE_SLOTS,
};
use crate::emulator::{GBA_HEIGHT, GBA_WIDTH};
use crate::persistence::battery_saves::{BatterySaveStore, StoredSave};
use crate::persistence::store::StoreResult;
use crate::runtime::registry::{
    add, parse, to_json, CommandContext, CommandRegistry, ErrorPayload, RiskLevel, RuntimeError,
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
                to_json(&blocking(move || emu.load(image)).await?)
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
    add_service(
        reg,
        &service,
        "emu_step_frames",
        "Pause, then advance an exact number of frames",
        RiskLevel::Control,
        json!({"frames": {"type": "integer", "minimum": 1, "maximum": MAX_STEP_FRAMES}}),
        |emu, r: StepParams| to_json(&emu.step_frames(r.frames)?),
    )?;
    add_service(
        reg,
        &service,
        "emu_input",
        "Hold exactly these buttons until the next emu_input. Bit mask: A=1, B=2, Select=4, \
         Start=8, Right=16, Left=32, Up=64, Down=128, R=256, L=512; 0 releases all",
        RiskLevel::Control,
        json!({"keys": {"type": "integer", "minimum": 0, "maximum": KEY_MASK}}),
        |emu, r: InputParams| to_json(&emu.set_keys(r.keys)?),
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
    )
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
    add(reg, name, desc, risk, schema(properties), move |p, _| {
        let emu = Arc::clone(&service);
        async move {
            let params: P = parse(p)?;
            blocking(move || f(&emu, params)).await
        }
    })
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
    use std::time::Duration;

    use tauri::ipc::{InvokeResponseBody, IpcResponse};

    use super::*;
    use crate::emulator::test_rom::{build_battery_rom, EWRAM, SAVED_BYTE, UNUSED_OFFSET};
    use crate::emulator::{FRAME_RGBA_BYTES, GBA_KEY_A};
    use crate::homebrew_fixture::rom_sha256_hex;
    use crate::mcp::gateway::McpGateway;
    use crate::persistence::store::ProjectStore;
    use crate::runtime::events::EventBus;
    use crate::runtime::registry::{register_core_commands, CallerKind, CommandContext};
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
}
