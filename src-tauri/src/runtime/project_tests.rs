use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use serde_json::json;

use super::tests::{blob_count, build_runtime, TempDir};
use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::homebrew_fixture::{build_homebrew_rom, EXPECTED_SHA256};
use crate::persistence::store::{Project, ProjectStore};
use crate::runtime::entities::AdapterCatalog;
use crate::runtime::events::{EventBus, StudioEventKind};
use crate::runtime::project::{
    register_project_commands_with_adapters, ProjectListResponse, ProjectSnapshot,
    RomLibraryResponse, RomProbeResult,
};
use crate::runtime::registry::{
    register_core_commands, CallerKind, CommandContext, CommandRegistry,
};
use crate::runtime::writer::ProjectWriter;
use crate::sdk::CapabilityKind;

fn build_runtime_with_emerald(
    dir: &Path,
    clock: Arc<AtomicI64>,
) -> (Arc<CommandRegistry>, CommandContext, Vec<u8>) {
    let (emerald_rom, adapter) = crate::adapters::gen3_engine::tests::synthetic_emerald_fixture();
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
    register_project_commands_with_adapters(
        &mut reg,
        Arc::new(GbaPlatformAdapter::new()),
        AdapterCatalog::new(vec![Arc::new(adapter)]),
    )
    .expect("register project");
    let ctx = CommandContext {
        caller: CallerKind::Ui,
        active_capabilities: BTreeSet::new(),
        writer,
        events,
    };
    (Arc::new(reg), ctx, emerald_rom)
}

#[tokio::test]
async fn multi_project_import_shares_base_blob_and_lists_paginated_newest_first() {
    let dir = TempDir::new("multi-import");
    let clock = Arc::new(AtomicI64::new(100));
    let (reg, ctx) = build_runtime(&dir.0, Arc::clone(&clock));
    let empty: ProjectListResponse = serde_json::from_value(
        reg.dispatch("project_list", json!({}), &ctx)
            .await
            .expect("empty list"),
    )
    .expect("parse empty list");
    assert!(empty.items.is_empty());
    assert_eq!(empty.total, 0);
    assert!(!empty.truncated);

    let rom_path = dir.0.join("homebrew.gba");
    fs::write(&rom_path, build_homebrew_rom()).expect("write homebrew");
    let import = |id: &str, title: &str| {
        let rom_path = rom_path.to_string_lossy().into_owned();
        reg.dispatch(
            "project_import",
            json!({"id": id, "title": title, "rom_path": rom_path}),
            &ctx,
        )
    };
    import("a-old", "First Hack").await.expect("first import");

    clock.store(200, Ordering::SeqCst);
    import("b-new", "Second Hack")
        .await
        .expect("second project from same ROM");
    assert_eq!(blob_count(&dir.0), 1);

    let mut mcp_ctx = ctx.clone();
    mcp_ctx.caller = CallerKind::McpAgent {
        client_id: "agent-1".into(),
    };
    let page1: ProjectListResponse = serde_json::from_value(
        reg.dispatch("project_list", json!({"limit": 1, "offset": 0}), &mcp_ctx)
            .await
            .expect("mcp list page 1"),
    )
    .expect("parse page 1");
    assert_eq!(page1.total, 2);
    assert_eq!(page1.items.len(), 1);
    assert_eq!(page1.items[0].project.id, "b-new");
    assert_eq!(page1.items[0].summary.layer, 1);
    assert!(page1.truncated);
    assert_eq!(page1.next_offset, Some(1));

    let page2: ProjectListResponse = serde_json::from_value(
        reg.dispatch("project_list", json!({"limit": 1, "offset": 1}), &ctx)
            .await
            .expect("ui list page 2"),
    )
    .expect("parse page 2");
    assert_eq!(page2.items.len(), 1);
    assert_eq!(page2.items[0].project.id, "a-old");
    assert!(!page2.truncated);
    assert_eq!(page2.next_offset, None);
}

#[tokio::test]
async fn rom_library_list_groups_base_roms_with_layer_summary_and_pagination() {
    let dir = TempDir::new("rom-library");
    let clock = Arc::new(AtomicI64::new(100));
    let (reg, ctx, emerald_rom) = build_runtime_with_emerald(&dir.0, Arc::clone(&clock));

    let hb_path = dir.0.join("homebrew.gba");
    fs::write(&hb_path, build_homebrew_rom()).expect("write hb");
    let em_path = dir.0.join("emerald.gba");
    fs::write(&em_path, &emerald_rom).expect("write emerald");

    reg.dispatch(
        "project_import",
        json!({"id": "p-hb", "title": "HB", "rom_path": hb_path.to_string_lossy()}),
        &ctx,
    )
    .await
    .expect("import hb");
    clock.store(200, Ordering::SeqCst);
    let em1: ProjectSnapshot = serde_json::from_value(
        reg.dispatch(
            "project_import",
            json!({"id": "p-em1", "title": "Em 1", "rom_path": em_path.to_string_lossy()}),
            &ctx,
        )
        .await
        .expect("import em1"),
    )
    .expect("parse em1");
    clock.store(300, Ordering::SeqCst);
    reg.dispatch(
        "project_create_from_base",
        json!({
            "id": "p-em2",
            "title": "Em 2",
            "base_blob_sha256": em1.project.base_blob_sha256
        }),
        &ctx,
    )
    .await
    .expect("create em2");

    let mut mcp_ctx = ctx.clone();
    mcp_ctx.caller = CallerKind::McpAgent {
        client_id: "agent-lib".into(),
    };
    let page1: RomLibraryResponse = serde_json::from_value(
        reg.dispatch(
            "rom_library_list",
            json!({"limit": 1, "offset": 0}),
            &mcp_ctx,
        )
        .await
        .expect("library page 1"),
    )
    .expect("parse library page 1");
    assert_eq!(page1.total, 2);
    assert!(page1.truncated);
    assert_eq!(page1.next_offset, Some(1));
    assert_eq!(page1.items.len(), 1);
    assert_eq!(
        page1.items[0].base_blob_sha256,
        em1.project.base_blob_sha256
    );
    assert_eq!(page1.items[0].project_count, 2);
    assert_eq!(page1.items[0].summary.layer, 2);
    assert!(page1.items[0].summary.profile_id.is_some());
    assert_eq!(
        page1.items[0].header.as_ref().map(|h| h.game_code.as_str()),
        Some("BPEE")
    );

    let page2: RomLibraryResponse = serde_json::from_value(
        reg.dispatch("rom_library_list", json!({"limit": 1, "offset": 1}), &ctx)
            .await
            .expect("library page 2"),
    )
    .expect("parse library page 2");
    assert!(!page2.truncated);
    assert_eq!(page2.next_offset, None);
    assert_eq!(page2.items.len(), 1);
    assert_eq!(page2.items[0].base_blob_sha256, EXPECTED_SHA256);
    assert_eq!(page2.items[0].project_count, 1);
    assert_eq!(page2.items[0].summary.layer, 1);
    assert!(page2.items[0].summary.profile_id.is_none());
    assert!(page2.items[0].summary.downgrade_reason.is_some());
}

#[tokio::test]
async fn rom_probe_dry_run_inspects_file_or_blob_and_fails_closed_without_mutating() {
    let dir = TempDir::new("rom-probe");
    let (reg, ctx, emerald_rom) = build_runtime_with_emerald(&dir.0, Arc::new(AtomicI64::new(100)));
    let mut mcp_ctx = ctx.clone();
    mcp_ctx.caller = CallerKind::McpAgent {
        client_id: "agent-probe".into(),
    };
    let mut rx = ctx.events.subscribe();

    let em_path = dir.0.join("emerald.gba");
    fs::write(&em_path, &emerald_rom).expect("write emerald");
    let hb_path = dir.0.join("homebrew.gba");
    fs::write(&hb_path, build_homebrew_rom()).expect("write hb");

    // UI dry-run probes file and returns Layer 2 match with zero DB/blob/event side effects.
    let probed_file: RomProbeResult = serde_json::from_value(
        reg.dispatch(
            "rom_probe",
            json!({"rom_path": em_path.to_string_lossy()}),
            &ctx,
        )
        .await
        .expect("probe emerald file"),
    )
    .expect("parse probe");
    assert_eq!(probed_file.header.game_code, "BPEE");
    assert_eq!(probed_file.summary.layer, 2);
    assert!(probed_file.summary.profile_id.is_some());
    assert!(probed_file.summary.downgrade_reason.is_none());
    assert!(probed_file
        .capabilities
        .iter()
        .any(|c| c.kind == CapabilityKind::EntityEdit && c.available));
    assert_eq!(blob_count(&dir.0), 0);
    assert!(ctx.writer.list_projects().await.expect("list").is_empty());
    assert!(rx.try_recv().is_err());

    // No agent, in-app or external, may read a path the user did not pick.
    let mut embedded_ctx = ctx.clone();
    embedded_ctx.caller = CallerKind::EmbeddedAgent {
        provider: "anthropic".into(),
    };
    for agent_ctx in [&mcp_ctx, &embedded_ctx] {
        let path_err = reg
            .dispatch("rom_probe", json!({"rom_path": "/etc/passwd"}), agent_ctx)
            .await
            .expect_err("agent rom_path must be rejected");
        assert_eq!(path_err.code(), "LOCAL_APPROVAL_REQUIRED");
    }

    // Neither or both inputs fail closed.
    assert_eq!(
        reg.dispatch("rom_probe", json!({}), &ctx)
            .await
            .expect_err("neither param")
            .code(),
        "INVALID_PARAMS"
    );
    assert_eq!(
        reg.dispatch(
            "rom_probe",
            json!({"rom_path": hb_path.to_string_lossy(), "base_blob_sha256": EXPECTED_SHA256}),
            &ctx
        )
        .await
        .expect_err("both params")
        .code(),
        "INVALID_PARAMS"
    );

    // Invalid SHA-256 and missing blob fail closed.
    assert_eq!(
        reg.dispatch("rom_probe", json!({"base_blob_sha256": "bad"}), &mcp_ctx)
            .await
            .expect_err("bad sha")
            .code(),
        "INVALID_PARAMS"
    );
    assert_eq!(
        reg.dispatch(
            "rom_probe",
            json!({"base_blob_sha256": "0".repeat(64)}),
            &mcp_ctx
        )
        .await
        .expect_err("missing blob")
        .code(),
        "NOT_FOUND"
    );

    // Corrupt .gba fails closed.
    let bad_path = dir.0.join("corrupt.gba");
    fs::write(&bad_path, b"not a gba rom").expect("write corrupt");
    assert_eq!(
        reg.dispatch(
            "rom_probe",
            json!({"rom_path": bad_path.to_string_lossy()}),
            &ctx
        )
        .await
        .expect_err("corrupt gba")
        .code(),
        "INVALID_PARAMS"
    );

    // Import homebrew, then MCP can dry-run probe it by base_blob_sha256 (Layer 1 downgrade).
    reg.dispatch(
        "project_import",
        json!({"id": "p-hb", "rom_path": hb_path.to_string_lossy()}),
        &ctx,
    )
    .await
    .expect("import hb");
    let probed_blob: RomProbeResult = serde_json::from_value(
        reg.dispatch(
            "rom_probe",
            json!({"base_blob_sha256": EXPECTED_SHA256}),
            &mcp_ctx,
        )
        .await
        .expect("mcp probe blob"),
    )
    .expect("parse blob probe");
    assert_eq!(probed_blob.header.game_code, "CHB0");
    assert_eq!(probed_blob.summary.layer, 1);
    assert!(probed_blob.summary.profile_id.is_none());
    assert!(probed_blob.summary.downgrade_reason.is_some());
    assert_eq!(blob_count(&dir.0), 1);
}

#[tokio::test]
async fn project_create_from_base_rename_and_delete_preserve_shared_blobs() {
    let dir = TempDir::new("lifecycle");
    let (reg, ctx) = build_runtime(&dir.0, Arc::new(AtomicI64::new(100)));
    let mut mcp_ctx = ctx.clone();
    mcp_ctx.caller = CallerKind::McpAgent {
        client_id: "agent-mut".into(),
    };

    let rom_path = dir.0.join("homebrew.gba");
    fs::write(&rom_path, build_homebrew_rom()).expect("write hb");
    reg.dispatch(
        "project_import",
        json!({"id": "p1", "title": "Base Hack", "rom_path": rom_path.to_string_lossy()}),
        &ctx,
    )
    .await
    .expect("import p1");

    let mut rx = ctx.events.subscribe();
    let snap: ProjectSnapshot = serde_json::from_value(
        reg.dispatch(
            "project_create_from_base",
            json!({
                "id": "p2",
                "title": "Sibling Hack",
                "base_blob_sha256": EXPECTED_SHA256
            }),
            &ctx,
        )
        .await
        .expect("create p2 from base"),
    )
    .expect("parse p2");
    assert_eq!(snap.project.id, "p2");
    assert_eq!(snap.project.head_rev, 0);
    assert_eq!(snap.project.base_blob_sha256, EXPECTED_SHA256);
    assert_eq!(blob_count(&dir.0), 1);
    assert_eq!(
        rx.try_recv().expect("opened").kind,
        StudioEventKind::ProjectOpened
    );
    assert_eq!(
        rx.try_recv().expect("chk").kind,
        StudioEventKind::CheckpointPinned
    );

    // Rename updates title and emits ProjectRenamed.
    let renamed: Project = serde_json::from_value(
        reg.dispatch(
            "project_rename",
            json!({"project_id": "p2", "title": "Renamed Sibling"}),
            &ctx,
        )
        .await
        .expect("rename p2"),
    )
    .expect("parse renamed");
    assert_eq!(renamed.title, "Renamed Sibling");
    assert_eq!(
        rx.try_recv().expect("renamed").kind,
        StudioEventKind::ProjectRenamed
    );

    // Delete removes p2, emits ProjectDeleted, and keeps shared base blob intact for p1.
    let deleted = reg
        .dispatch("project_delete", json!({"project_id": "p2"}), &ctx)
        .await
        .expect("delete p2");
    assert_eq!(deleted["deleted_project_id"], "p2");
    assert_eq!(deleted["base_blob_sha256"], EXPECTED_SHA256);
    assert_eq!(
        rx.try_recv().expect("deleted").kind,
        StudioEventKind::ProjectDeleted
    );
    assert_eq!(blob_count(&dir.0), 1);
    assert_eq!(
        reg.dispatch("project_get", json!({"project_id": "p2"}), &ctx)
            .await
            .expect_err("p2 deleted")
            .code(),
        "NOT_FOUND"
    );
    reg.dispatch("project_get", json!({"project_id": "p1"}), &ctx)
        .await
        .expect("p1 still intact");

    // All three lifecycle mutations reject MCP callers with LOCAL_APPROVAL_REQUIRED.
    for (cmd, params) in [
        (
            "project_create_from_base",
            json!({"id": "p3", "title": "No", "base_blob_sha256": EXPECTED_SHA256}),
        ),
        (
            "project_rename",
            json!({"project_id": "p1", "title": "Nope"}),
        ),
        ("project_delete", json!({"project_id": "p1"})),
    ] {
        let err = reg
            .dispatch(cmd, params, &mcp_ctx)
            .await
            .expect_err("MCP must be blocked");
        assert_eq!(err.code(), "LOCAL_APPROVAL_REQUIRED");
    }
}
