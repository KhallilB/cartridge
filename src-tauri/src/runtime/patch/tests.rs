use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::Value;
use tempfile::TempDir;

use super::*;
use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3_engine::tests::synthetic_emerald_fixture;
use crate::adapters::gen3_engine::Gen3Adapter;
use crate::homebrew_fixture::{build_homebrew_rom, rom_sha256_hex};
use crate::persistence::bps::{apply_bps, create_bps};
use crate::persistence::store::{CheckpointKind, ProjectStore};
use crate::practice_fixture::build_practice_game_for_authoring;
use crate::runtime::entities::register_entity_commands;
use crate::runtime::events::{EventBus, StudioEventKind};
use crate::runtime::project::{register_project_commands_with_adapters, MAX_ROM_BYTES};
use crate::runtime::registry::{register_core_commands, CallerKind, CommandContext};
use crate::runtime::writer::{ProjectWriter, ProposalDraft};

/// One project `p1` holding the clean-room Gen 3 ROM, driven as the UI or as an MCP agent.
struct Studio {
    reg: CommandRegistry,
    ui: CommandContext,
    mcp: CommandContext,
    rom: Vec<u8>,
    dir: TempDir,
}

impl Studio {
    async fn new() -> Self {
        Self::with_game(synthetic_emerald_fixture()).await
    }

    async fn with_game((rom, adapter): (Vec<u8>, Gen3Adapter)) -> Self {
        let dir = tempfile::tempdir().expect("test directory");
        let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
        let catalog = AdapterCatalog::new(vec![Arc::new(adapter)]);
        let mut reg = CommandRegistry::new();
        register_core_commands(&mut reg).expect("core");
        register_project_commands_with_adapters(&mut reg, Arc::clone(&platform), catalog.clone())
            .expect("project");
        register_entity_commands(&mut reg, Arc::clone(&platform), catalog.clone())
            .expect("entities");
        register_patch_commands(&mut reg, platform, catalog, dir.path().join("patches"))
            .expect("patches");

        let events = EventBus::default();
        let store = ProjectStore::open_unchecked(dir.path()).expect("store");
        let ui = CommandContext {
            caller: CallerKind::Ui,
            active_capabilities: BTreeSet::new(),
            writer: ProjectWriter::spawn(store, events.clone()).expect("writer"),
            events,
        };
        let mcp = CommandContext {
            caller: CallerKind::McpAgent {
                client_id: "agent".into(),
            },
            ..ui.clone()
        };
        let source = dir.path().join("source.gba");
        fs::write(&source, &rom).expect("write rom");
        reg.dispatch(
            "project_import",
            json!({"id": "p1", "rom_path": source.to_string_lossy()}),
            &ui,
        )
        .await
        .expect("import");
        Self {
            dir,
            reg,
            ui,
            mcp,
            rom,
        }
    }

    async fn ui(&self, cmd: &str, params: Value) -> Result<Value, RuntimeError> {
        self.reg.dispatch(cmd, params, &self.ui).await
    }

    async fn mcp(&self, cmd: &str, params: Value) -> Result<Value, RuntimeError> {
        self.reg.dispatch(cmd, params, &self.mcp).await
    }

    async fn commit(&self, proposal_id: &str) -> Result<Value, RuntimeError> {
        let params = json!({"project_id": "p1", "proposal_id": proposal_id});
        self.ui("changes_commit", params).await
    }

    /// Writes a patch outside the project and stages it through the UI's absolute path.
    async fn import(&self, req: &str, rev: i64, patch: &[u8]) -> Result<Value, RuntimeError> {
        let file = self
            .dir
            .path()
            .join(format!("{}.bps", rom_sha256_hex(patch)));
        fs::write(&file, patch).expect("write patch");
        self.ui(
            "patch_apply_propose",
            import_params(req, rev, &file.to_string_lossy()),
        )
        .await
    }

    fn files(&self, folder: &str) -> usize {
        count_files(&self.dir.path().join(folder))
    }
}

fn count_files(dir: &Path) -> usize {
    fs::read_dir(dir).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .map(|e| {
                if e.path().is_dir() {
                    count_files(&e.path())
                } else {
                    1
                }
            })
            .sum()
    })
}

fn import_params(req: &str, rev: i64, handle: &str) -> Value {
    json!({
        "id": format!("prop-{req}"),
        "project_id": "p1",
        "request_id": req,
        "source_rev": rev,
        "expected_revision": rev,
        "patch_handle": handle
    })
}

fn export_params(base: &[u8], rev: i64, handle: &str) -> Value {
    json!({
        "project_id": "p1",
        "base_sha256": rom_sha256_hex(base),
        "target_rev": rev,
        "dest_handle": handle
    })
}

fn edit_available(caps: &Value) -> bool {
    let caps = caps.as_array().expect("capabilities");
    let edit = caps.iter().find(|c| c["kind"] == "entity_edit");
    edit.expect("entity_edit")["available"] == true
}

/// The stored payload, which is all the approval card gets to show.
fn approval_summary(staged: &Value) -> Value {
    let payload = staged["proposal"]["patch_json"].as_str().expect("payload");
    serde_json::from_str(payload).expect("json")
}

#[tokio::test]
async fn exported_patch_rebuilds_the_committed_revision_and_imports_back() {
    let s = Studio::new().await;
    s.ui(
        "changes_propose",
        json!({
            "id": "edit", "project_id": "p1", "request_id": "edit", "expected_revision": 0,
            "what_changes": "Something in the test game changes",
            "patches": [{"name": "Test part", "offset": 0x0802, "bytes": [42]}]
        }),
    )
    .await
    .expect("propose");
    let rev1 = s.commit("edit").await.expect("commit");

    let out = s
        .mcp("patch_export", export_params(&s.rom, 1, "v1.bps"))
        .await
        .expect("export");
    let patch = fs::read(out["path"].as_str().expect("path")).expect("read patch");
    let rebuilt = apply_bps(&s.rom, &patch).expect("apply to base");
    assert_eq!(rom_sha256_hex(&rebuilt), rev1["blob_sha256"]);
    assert_eq!(out["target_sha256"], rev1["blob_sha256"]);

    // Repeating the export keeps one automatic checkpoint on the exported revision.
    s.mcp("patch_export", export_params(&s.rom, 1, "copy.bps"))
        .await
        .expect("export again");
    let pins = s.ui.writer.list_checkpoints("p1", 0, 10).await;
    let pins = pins.expect("checkpoints").items;
    let on_export: Vec<_> = pins.iter().filter(|c| c.rev == 1).collect();
    assert_eq!(on_export.len(), 1, "{pins:?}");
    assert_eq!(on_export[0].kind, CheckpointKind::Auto);

    // An edited head still proves its profile through the original base ROM.
    let mut edited_again = rebuilt.clone();
    edited_again[0x0802] = 43;
    let onto_edit = s
        .import("onto-edit", 1, &create_bps(&rebuilt, &edited_again))
        .await
        .expect("import onto edited head");
    assert!(edit_available(&onto_edit["capabilities"]));

    // Back on the base bytes, the same handle restores the edited ROM.
    s.ui(
        "changes_revert_propose",
        json!({
            "id": "undo", "project_id": "p1", "request_id": "undo",
            "target_revision": 0, "expected_revision": 1
        }),
    )
    .await
    .expect("undo");
    s.commit("undo").await.expect("commit undo");
    let staged = s
        .mcp("patch_apply_propose", import_params("back", 2, "v1.bps"))
        .await
        .expect("import");
    assert!(edit_available(&staged["capabilities"]));
    let restored = s.commit("prop-back").await.expect("commit import");
    assert_eq!(restored["rev"], 3);
    assert_eq!(restored["blob_sha256"], rev1["blob_sha256"]);
}

#[tokio::test]
async fn import_only_stages_and_downgrades_when_the_profile_no_longer_matches() {
    let s = Studio::new().await;
    let mut bad_signature = s.rom.clone();
    bad_signature[0x0400] ^= 0x01;
    let expanded = [s.rom.as_slice(), &[0xFF; 0x1000]].concat();

    for (req, candidate, reason, changed_bytes) in [
        ("signature", &bad_signature, "A change moved something", 1),
        ("expanded", &expanded, "A change moved something", 0x1000),
    ] {
        let staged = s
            .import(req, 0, &create_bps(&s.rom, candidate))
            .await
            .expect("stage");
        assert_eq!(staged["proposal"]["status"], "pending");
        assert_eq!(staged["candidate_sha256"], rom_sha256_hex(candidate));
        assert!(!edit_available(&staged["capabilities"]));
        assert!(staged["capabilities"].to_string().contains(reason));
        let summary = approval_summary(&staged);
        assert_eq!(
            summary["capabilities_lost"],
            json!(["entity_read", "entity_edit"])
        );
        assert_eq!(summary["changed_bytes"], changed_bytes);
    }

    // The project keeps its head and its Layer 2 profile until the user approves.
    let project = s.ui("project_get", json!({"project_id": "p1"})).await;
    let project = project.expect("project");
    assert_eq!(project["project"]["head_rev"], 0);
    assert!(edit_available(&project["capabilities"]));

    let rev = s.commit("prop-expanded").await.expect("commit");
    assert_eq!(rev["blob_sha256"], rom_sha256_hex(&expanded));
    let err = s
        .ui("entity_schemas", json!({"project_id": "p1"}))
        .await
        .expect_err("Layer 2 is off");
    assert_eq!(err.code(), "CAPABILITY_DENIED");
}

#[tokio::test]
async fn wrong_base_is_an_artifact_mismatch_and_writes_nothing() {
    let s = Studio::new().await;
    let other = build_homebrew_rom();
    let mut rx = s.ui.events.subscribe();

    let err = s
        .mcp("patch_export", export_params(&other, 0, "v1.bps"))
        .await
        .expect_err("wrong base");
    assert_eq!(err.code(), "ARTIFACT_MISMATCH");
    assert_eq!(s.files("patches"), 0);

    let mut edited = other.clone();
    edited[0xE0] ^= 1;
    let err = s
        .import("wrong", 0, &create_bps(&other, &edited))
        .await
        .expect_err("wrong source");
    assert_eq!(err.code(), "ARTIFACT_MISMATCH");
    assert_eq!(s.files("blobs"), 1);
    assert_eq!(
        s.ui.writer.list_proposals("p1").await.expect("list").len(),
        0
    );
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn import_refuses_stale_unbootable_and_oversized_patches_without_staging() {
    let s = Studio::new().await;
    let mut bad_header = s.rom.clone();
    bad_header[0xBD] ^= 1;
    // Valid header, so only the size limit can refuse it.
    let mut oversized = s.rom.clone();
    oversized.resize(MAX_ROM_BYTES + 1, 0xFF);

    for (req, rev, candidate, code) in [
        ("stale", 7, &s.rom, "REVISION_CONFLICT"),
        ("header", 0, &bad_header, "INVALID_PARAMS"),
        ("oversized", 0, &oversized, "INVALID_PARAMS"),
    ] {
        let patch = create_bps(&s.rom, candidate);
        let err = s.import(req, rev, &patch).await.expect_err(req);
        assert_eq!(err.code(), code, "{req}: {err}");
    }
    assert_eq!(s.files("blobs"), 1);
    assert_eq!(
        s.ui.writer.list_proposals("p1").await.expect("list").len(),
        0
    );
}

#[tokio::test]
async fn a_request_id_keeps_naming_its_first_import() {
    let s = Studio::new().await;
    let mut edited = s.rom.clone();
    edited[0x0802] = 42;
    let patch = create_bps(&s.rom, &edited);
    edited[0x0802] = 43;
    let other_patch = create_bps(&s.rom, &edited);
    let mut rx = s.ui.events.subscribe();

    let first = s.import("same", 0, &patch).await.expect("stage");
    assert_eq!(s.import("same", 0, &patch).await, Ok(first));
    let created = rx.try_recv().expect("one event");
    assert_eq!(created.kind, StudioEventKind::ProposalCreated);
    assert!(rx.try_recv().is_err());

    let reused = s.import("same", 0, &other_patch).await;
    assert_eq!(reused.expect_err("other patch").code(), "INVALID_PARAMS");
    assert_eq!(s.files("blobs"), 2);

    // A lost reply can be retried after the user has already approved the import.
    s.commit("prop-same").await.expect("commit");
    let retried = s.import("same", 0, &patch).await.expect("retry");
    assert_eq!(retried["proposal"]["status"], "committed");

    // The same patch against a later head is a new import, not this one.
    s.ui(
        "changes_revert_propose",
        json!({
            "id": "undo", "project_id": "p1", "request_id": "undo",
            "target_revision": 0, "expected_revision": 1
        }),
    )
    .await
    .expect("undo");
    s.commit("undo").await.expect("commit undo");
    let file = s.dir.path().join(format!("{}.bps", rom_sha256_hex(&patch)));
    let mut params = import_params("same", 0, &file.to_string_lossy());
    params["expected_revision"] = json!(2);
    let moved = s.ui("patch_apply_propose", params).await;
    assert_eq!(moved.expect_err("other revision").code(), "INVALID_PARAMS");
}

#[tokio::test]
async fn mcp_clients_cannot_name_filesystem_paths() {
    let s = Studio::new().await;
    let outside = s.dir.path().join("outside.bps");
    fs::write(&outside, create_bps(&s.rom, &s.rom)).expect("write patch");
    let absent = s.dir.path().join("absent.bps");

    for params in [
        s.mcp(
            "patch_export",
            export_params(&s.rom, 0, &absent.to_string_lossy()),
        ),
        s.mcp("patch_export", export_params(&s.rom, 0, "../absent.bps")),
    ] {
        assert_eq!(params.await.expect_err("path").code(), "INVALID_PARAMS");
    }
    let import = import_params("out", 0, &outside.to_string_lossy());
    let err = s.mcp("patch_apply_propose", import.clone()).await;
    assert_eq!(err.expect_err("path").code(), "INVALID_PARAMS");
    assert!(!absent.exists());

    s.ui("patch_apply_propose", import).await.expect("ui path");
    s.ui(
        "patch_export",
        export_params(&s.rom, 0, &absent.to_string_lossy()),
    )
    .await
    .expect("ui path");
    assert!(absent.exists());
}

#[tokio::test]
async fn only_a_finished_ui_export_replaces_an_existing_file() {
    let s = Studio::new().await;
    let picked = s.dir.path().join("picked.bps");
    fs::write(&picked, b"old patch").expect("write old");
    let export = |base: &[u8], replace: bool| {
        let mut params = export_params(base, 0, &picked.to_string_lossy());
        params["replace_existing"] = json!(replace);
        s.ui("patch_export", params)
    };
    let assert_kept = |case: &str| {
        assert_eq!(fs::read(&picked).expect("read"), b"old patch", "{case}");
        let mut entries = fs::read_dir(s.dir.path()).expect("list");
        let tmp = entries.any(|e| e.expect("entry").path().extension() == Some("tmp".as_ref()));
        assert!(!tmp, "{case} left a temporary file");
    };

    let refused = export(&s.rom, false).await.expect_err("not confirmed");
    assert_eq!(refused.code(), "INVALID_PARAMS");
    assert_kept("unconfirmed");

    let wrong_base = export(&build_homebrew_rom(), true).await;
    assert_eq!(wrong_base.expect_err("base").code(), "ARTIFACT_MISMATCH");
    assert_kept("wrong base");

    let db = rusqlite::Connection::open(s.dir.path().join("cartridge.db")).expect("open db");
    db.execute_batch("ALTER TABLE checkpoints RENAME TO hidden")
        .expect("break checkpoints");
    export(&s.rom, true).await.expect_err("checkpoint fails");
    assert_kept("failed checkpoint");
    db.execute_batch("ALTER TABLE hidden RENAME TO checkpoints")
        .expect("restore checkpoints");

    export(&s.rom, true).await.expect("replace");
    let patch = fs::read(&picked).expect("read new");
    assert_eq!(apply_bps(&s.rom, &patch), Ok(s.rom.clone()));
}

#[tokio::test]
async fn mcp_clients_cannot_replace_a_patch() {
    let s = Studio::new().await;
    let mut params = export_params(&s.rom, 0, "v1.bps");
    let out = s.mcp("patch_export", params.clone()).await.expect("export");
    let path = out["path"].as_str().expect("path");
    fs::write(path, b"old patch").expect("write old");

    params["replace_existing"] = json!(true);
    let err = s.mcp("patch_export", params).await.expect_err("agent");
    assert_eq!(err.code(), "INVALID_PARAMS");
    assert!(
        err.to_string().contains("Only the person can replace"),
        "{err}"
    );
    assert_eq!(fs::read(path).expect("read"), b"old patch");
}

#[tokio::test]
async fn a_patch_for_the_original_rom_imports_after_edits() {
    let s = Studio::new().await;
    s.ui(
        "changes_propose",
        json!({
            "id": "edit", "project_id": "p1", "request_id": "edit", "expected_revision": 0,
            "what_changes": "Something in the test game changes",
            "patches": [{"name": "Test part", "offset": 0x0802, "bytes": [42]}]
        }),
    )
    .await
    .expect("propose");
    s.commit("edit").await.expect("commit");
    let mut hack = s.rom.clone();
    hack[0x0803] = 7;
    let patch = s.dir.path().join("hack.bps");
    fs::write(&patch, create_bps(&s.rom, &hack)).expect("write patch");

    let mut params = import_params("hack", 0, &patch.to_string_lossy());
    let stale = s.ui("patch_apply_propose", params.clone()).await;
    assert_eq!(stale.expect_err("stale head").code(), "REVISION_CONFLICT");

    params["expected_revision"] = json!(1);
    let staged = s.ui("patch_apply_propose", params.clone()).await;
    let staged = staged.expect("stage");
    // The approver must be able to see that the import does not build on the head.
    let summary = approval_summary(&staged);
    assert_eq!(summary["source_rev"], 0);
    // Counted against the head: the import's own byte and the edit it undoes.
    assert_eq!(summary["changed_bytes"], 2);
    assert_eq!(summary["capabilities_lost"], json!([]));

    params["source_rev"] = json!(9);
    params["request_id"] = json!("absent");
    params["id"] = json!("absent");
    let absent = s.ui("patch_apply_propose", params).await;
    assert_eq!(absent.expect_err("no such revision").code(), "NOT_FOUND");

    let rev = s.commit("prop-hack").await.expect("commit");
    assert_eq!(rev["rev"], 2);
    assert_eq!(rev["blob_sha256"], rom_sha256_hex(&hack));
}

#[tokio::test]
async fn an_import_can_repair_a_head_that_no_longer_probes() {
    let s = Studio::new().await;
    s.ui(
        "changes_propose",
        json!({
            "id": "break", "project_id": "p1", "request_id": "break", "expected_revision": 0,
            "what_changes": "Something in the test game changes",
            "patches": [{"name": "Test part", "offset": 0xB2, "bytes": [0]}]
        }),
    )
    .await
    .expect("propose");
    s.commit("break").await.expect("commit");

    let patch = s.dir.path().join("repair.bps");
    fs::write(&patch, create_bps(&s.rom, &s.rom)).expect("write patch");
    let mut params = import_params("repair", 0, &patch.to_string_lossy());
    params["expected_revision"] = json!(1);
    let staged = s.ui("patch_apply_propose", params).await.expect("stage");
    let summary = approval_summary(&staged);
    assert_eq!(summary["changed_bytes"], 1);
    assert_eq!(summary["capabilities_lost"], json!([]));
}

#[tokio::test]
async fn a_refused_import_leaves_no_rom_behind() {
    let s = Studio::new().await;
    s.import("first", 0, &create_bps(&s.rom, &s.rom))
        .await
        .expect("stage");
    let blobs = s.files("blobs");
    let mut edited = s.rom.clone();
    edited[0x0802] = 42;
    let patch = s.dir.path().join("edit.bps");
    fs::write(&patch, create_bps(&s.rom, &edited)).expect("write patch");

    for (id, request_id) in [(" ", "r2"), ("p2", " "), ("prop-first", "r2")] {
        let mut params = import_params("x", 0, &patch.to_string_lossy());
        params["id"] = json!(id);
        params["request_id"] = json!(request_id);
        let err = s.ui("patch_apply_propose", params).await;
        assert_eq!(err.expect_err(id).code(), "INVALID_PARAMS");
        assert_eq!(s.files("blobs"), blobs, "{id:?} {request_id:?}");
    }
}

#[tokio::test]
async fn an_abandoned_export_still_pins_and_announces_its_checkpoint() {
    let s = Studio::new().await;
    let mut rx = s.ui.events.subscribe();
    let params = export_params(&s.rom, 0, "v1.bps");
    let started = async {
        while s.files("patches") == 0 {
            tokio::task::yield_now().await;
        }
    };
    // Leaving the select drops the export, as the MCP gateway does on a timeout.
    tokio::select! {
        biased;
        () = started => {}
        _ = s.mcp("patch_export", params.clone()) => {}
    }
    let event = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await;
    let event = event.expect("export finishes unattended").expect("event");
    assert_eq!(event.kind, StudioEventKind::CheckpointPinned);

    s.mcp("patch_export", params).await.expect("repeat");
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn patch_jobs_never_overlap() {
    let slot = JobSlot::new();
    let running = Arc::new(AtomicUsize::new(0));
    let job = || {
        let running = Arc::clone(&running);
        slot.clone().run(async move {
            let others = running.fetch_add(1, Ordering::SeqCst);
            tokio::task::yield_now().await;
            running.fetch_sub(1, Ordering::SeqCst);
            Ok(others)
        })
    };
    assert_eq!(tokio::join!(job(), job()), (Ok(0), Ok(0)));
}

/// Only new bytes from an agent are kept off a map's lists, not versions the person already had.
#[tokio::test]
async fn going_back_and_importing_still_bring_people_back() {
    let s = Studio::with_game(build_practice_game_for_authoring()).await;
    let mut more = s.rom.clone();
    more.copy_within(0x1200..0x1230, 0x5020);
    more.copy_within(0x1218..0x1230, 0x5050);
    more[0x5050] = 3;
    more[0x1060] = 3;
    more[0x1064..0x1068].copy_from_slice(&[0x20, 0x50, 0x00, 0x08]);
    let patches: Vec<_> = [0x1060..0x1068, 0x5020..0x5068]
        .into_iter()
        .map(|part| json!({"offset": part.start, "bytes": more[part]}))
        .collect();
    let added = ProposalDraft {
        id: "add".into(),
        project_id: "p1".into(),
        request_id: "add".into(),
        expected_revision: 0,
        patch_json: json!({"kind": "byte_patches", "patches": patches}).to_string(),
        replaces: None,
    };
    s.ui.writer.propose(added).await.expect("propose");
    let with_more = s.commit("add").await.expect("commit")["blob_sha256"].clone();
    assert_eq!(with_more, rom_sha256_hex(&more));
    let pin = json!({"project_id": "p1", "rev": 1, "label": "Three people"});
    let pin = s.ui("checkpoint_pin", pin).await.expect("pin");
    s.mcp("patch_export", export_params(&s.rom, 1, "more.bps"))
        .await
        .expect("export");

    let to = |id: &str, target: i64, latest: i64| {
        json!({"id": id, "project_id": "p1", "request_id": id,
            "target_revision": target, "expected_revision": latest})
    };
    let back = |id: &str, latest: i64| to(id, 0, latest);
    let undo = s.mcp("changes_revert_propose", back("undo", 1)).await;
    undo.expect("undo");
    s.commit("undo").await.expect("undone");
    let redo = s.mcp("changes_revert_propose", to("redo", 1, 2)).await;
    redo.expect("back to more people");
    let redone = s.commit("redo").await.expect("redone");
    assert_eq!(redone["blob_sha256"], with_more);

    let undo = s.mcp("changes_revert_propose", back("undo-again", 3)).await;
    undo.expect("undo");
    s.commit("undo-again").await.expect("undone");
    let rewind = json!({"project_id": "p1", "checkpoint_id": pin["id"]});
    let rewound = s.ui("checkpoint_rewind", rewind).await.expect("rewind");
    assert_eq!(rewound["blob_sha256"], with_more, "{rewound}");

    let undo = s
        .mcp("changes_revert_propose", back("undo-rewind", 5))
        .await;
    undo.expect("undo");
    s.commit("undo-rewind").await.expect("undone");
    let import = s.mcp(
        "patch_apply_propose",
        import_params("import", 6, "more.bps"),
    );
    let import = import.await.expect("import");
    assert!(edit_available(&import["capabilities"]));
    let imported = s.commit("prop-import").await.expect("imported");
    assert_eq!(imported["blob_sha256"], with_more);
}
