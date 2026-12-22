import { describe, expect, it, vi } from "vitest";
import { createPreviewStudioClient, createTauriStudioClient } from "./client";
import {
  parseCheckpointListResponse,
  parseCheckpointPinnedEvent,
  parseCheckpointRecord,
  parseCliAgentCheckList,
  parseCommandMetaList,
  parseEntitySchemasResponse,
  parseEntitySearchResponse,
  parseErrorPayload,
  parseLocalModelList,
  parseMcpClientStatusList,
  parseProjectSnapshot,
  parseProposalList,
  parseStudioEvent,
} from "./contracts";

describe("IPC boundary parsers (fail-closed)", () => {
  it("parses valid StudioEvent payloads including known and custom kinds", () => {
    const known = parseStudioEvent({
      seq: 7,
      project_id: "proj-1",
      kind: "revision.committed",
      payload: { rev: 2 },
      timestamp_ms: 1_700_000_000_000,
    });
    expect(known.ok).toBe(true);
    if (known.ok) {
      expect(known.value.seq).toBe(7);
      expect(known.value.kind).toBe("revision.committed");
    }

    const custom = parseStudioEvent({
      seq: 8,
      project_id: "proj-1",
      kind: "custom.sync",
      payload: null,
      timestamp_ms: 0,
    });
    expect(custom.ok).toBe(true);
    if (custom.ok) {
      expect(custom.value.kind).toBe("custom.sync");
    }
  });

  it("fails closed on malformed StudioEvent payloads without throwing", () => {
    const badInputs: unknown[] = [
      null,
      "not-an-object",
      [],
      { seq: -1, project_id: "p1", kind: "project.opened", payload: {}, timestamp_ms: 1 },
      { seq: 1.5, project_id: "p1", kind: "project.opened", payload: {}, timestamp_ms: 1 },
      { seq: 1, project_id: "", kind: "project.opened", payload: {}, timestamp_ms: 1 },
      { seq: 1, project_id: "p1", kind: "", payload: {}, timestamp_ms: 1 },
      { seq: 1, project_id: "p1", kind: "project.opened", payload: {}, timestamp_ms: -5 },
    ];
    for (const input of badInputs) {
      const res = parseStudioEvent(input);
      expect(res.ok).toBe(false);
    }
  });

  it("normalizes structured ErrorPayload, Error instances, strings, and unknown rejections", () => {
    expect(
      parseErrorPayload({ code: "CAPABILITY_DENIED", message: "missing entity_read" }),
    ).toEqual({
      code: "CAPABILITY_DENIED",
      message: "missing entity_read",
    });
    expect(parseErrorPayload(new Error("transport closed"))).toEqual({
      code: "IPC_ERROR",
      message: "transport closed",
    });
    expect(parseErrorPayload("raw failure")).toEqual({
      code: "IPC_ERROR",
      message: "raw failure",
    });
    expect(parseErrorPayload({ unexpected: true })).toEqual({
      code: "UNKNOWN_ERROR",
      message: "Unknown IPC error",
    });
  });

  it("parses valid ProjectSnapshot and rejects unknown capability kinds", () => {
    const valid = parseProjectSnapshot({
      project: {
        id: "proj-hb",
        title: "CARTRIDGE_HB",
        base_blob_sha256: "abc123",
        head_rev: 0,
        created_at: 100,
      },
      header: {
        platform_id: "gba",
        title: "CARTRIDGE_HB",
        game_code: "CHB0",
        maker_code: "00",
        version: 0,
        header_checksum_valid: true,
        rom_size: 256,
        sha256: "abc123",
      },
      head_blob_sha256: "abc123",
      capabilities: [
        { kind: "hex_inspect", available: true, reason: null },
        { kind: "entity_read", available: false, reason: "no Layer 2 game profile matched" },
      ],
    });
    expect(valid.ok).toBe(true);

    const invalidCap = parseProjectSnapshot({
      project: {
        id: "proj-hb",
        title: "CARTRIDGE_HB",
        base_blob_sha256: "abc123",
        head_rev: 0,
        created_at: 100,
      },
      header: {
        platform_id: "gba",
        title: "CARTRIDGE_HB",
        game_code: "CHB0",
        maker_code: "00",
        version: 0,
        header_checksum_valid: true,
        rom_size: 256,
        sha256: "abc123",
      },
      head_blob_sha256: "abc123",
      capabilities: [{ kind: "unknown_cap", available: true, reason: null }],
    });
    expect(invalidCap.ok).toBe(false);
  });

  it("parses EntitySchemasResponse, EntitySearchResponse, Proposal list, and CommandMeta list", () => {
    const schemas = parseEntitySchemasResponse({
      project_id: "p1",
      rev: 0,
      profile_id: "generic-profile",
      schemas: [
        {
          id: "records",
          label: "Records",
          fields: [
            {
              name: "value",
              label: "Value",
              field_type: { kind: "u8" },
              constraints: { min: 0, max: 255, readonly: false },
            },
          ],
        },
      ],
    });
    expect(schemas.ok).toBe(true);

    const search = parseEntitySearchResponse({
      project_id: "p1",
      rev: 0,
      schema_id: "records",
      items: [{ id: "0", label: "Entry Alpha" }],
      total: 1,
      offset: 0,
      limit: 50,
      truncated: false,
      next_offset: null,
    });
    expect(search.ok).toBe(true);

    const proposals = parseProposalList([
      {
        id: "prop-1",
        project_id: "p1",
        request_id: "req-1",
        expected_revision: 0,
        patch_json: "{}",
        status: "pending",
        reject_reason: null,
        expires_at: 500,
        created_at: 100,
      },
    ]);
    expect(proposals.ok).toBe(true);

    const commands = parseCommandMetaList([
      {
        name: "project_get",
        description: "Fetch project snapshot",
        risk: "read_only",
        required_capabilities: [],
        input_schema: { type: "object" },
      },
    ]);
    expect(commands.ok).toBe(true);

    expect(parseEntitySearchResponse({ project_id: "p1" }).ok).toBe(false);
    expect(parseProposalList([{ id: 123 }]).ok).toBe(false);
    expect(parseCommandMetaList([{ name: "x", risk: "invalid_risk" }]).ok).toBe(false);
  });

  it("parses CheckpointRecord, checkpoint list, and checkpoint.pinned events fail-closed", () => {
    const validRecord = {
      id: "chk-0123456789abcdef",
      project_id: "proj-1",
      rev: 0,
      label: "Initial import",
      kind: "auto",
      summary: "base",
      blob_sha256: "a".repeat(64),
      created_at: 100,
    };
    const parsed = parseCheckpointRecord(validRecord);
    expect(parsed.ok).toBe(true);
    if (parsed.ok) {
      expect(parsed.value.kind).toBe("auto");
      expect(parsed.value.label).toBe("Initial import");
    }

    const list = parseCheckpointListResponse({
      project_id: "proj-1",
      items: [validRecord, { ...validRecord, id: "chk-2", kind: "manual" }],
      total: 3,
      offset: 0,
      limit: 2,
      truncated: true,
      next_offset: 2,
    });
    expect(list.ok).toBe(true);
    if (list.ok) {
      expect(list.value.items).toHaveLength(2);
      expect(list.value.next_offset).toBe(2);
    }
    expect(parseCheckpointListResponse({ project_id: "proj-1", items: [] }).ok).toBe(false);
    expect(
      parseCheckpointListResponse({
        project_id: "proj-1",
        items: [validRecord],
        total: 1,
        offset: 0,
        limit: 50,
        truncated: false,
        next_offset: -1,
      }).ok,
    ).toBe(false);

    const pinned = parseCheckpointPinnedEvent({
      seq: 2,
      project_id: "proj-1",
      kind: "checkpoint.pinned",
      payload: validRecord,
      timestamp_ms: 1000,
    });
    expect(pinned.ok).toBe(true);
    if (pinned.ok) {
      expect(pinned.value.payload.id).toBe(validRecord.id);
    }

    expect(parseCheckpointRecord({ ...validRecord, kind: "bogus" }).ok).toBe(false);
    expect(parseCheckpointRecord({ ...validRecord, label: "   " }).ok).toBe(false);
    expect(parseCheckpointRecord({ ...validRecord, rev: -1 }).ok).toBe(false);
    expect(
      parseCheckpointPinnedEvent({
        seq: 3,
        project_id: "proj-1",
        kind: "project.opened",
        payload: validRecord,
        timestamp_ms: 1000,
      }).ok,
    ).toBe(false);
    expect(
      parseCheckpointPinnedEvent({
        seq: 4,
        project_id: "proj-1",
        kind: "checkpoint.pinned",
        payload: { bad: true },
        timestamp_ms: 1000,
      }).ok,
    ).toBe(false);
  });

  it("parses MCP client statuses, CLI agent checks, and local models fail-closed", () => {
    const clients = parseMcpClientStatusList([
      {
        id: "claude",
        label: "Claude Code",
        config_path: "/Users/dev/.claude.json",
        detected: true,
        registered: false,
        shim_ready: true,
        entry_preview: '{"mcpServers":{}}',
      },
    ]);
    expect(clients.ok).toBe(true);
    if (clients.ok) {
      expect(clients.value[0]?.configPath).toBe("/Users/dev/.claude.json");
      expect(clients.value[0]?.shimReady).toBe(true);
    }
    expect(parseMcpClientStatusList([{ id: "", label: "bad" }]).ok).toBe(false);
    expect(parseMcpClientStatusList("not-an-array").ok).toBe(false);

    const checks = parseCliAgentCheckList([
      {
        id: "codex",
        label: "Codex CLI",
        executable: "codex",
        executable_path: "/usr/local/bin/codex",
        version: "0.42.0",
        installed: true,
        can_invoke: true,
        mcp_registered: false,
        status: "needs_mcp",
        detail: "missing mcp entry",
        recommended_fix: "Connect Codex CLI below.",
      },
    ]);
    expect(checks.ok).toBe(true);
    if (checks.ok) {
      expect(checks.value[0]?.recommendedFix).toBe("Connect Codex CLI below.");
    }
    expect(
      parseCliAgentCheckList([
        {
          id: "codex",
          label: "Codex CLI",
          executable: "codex",
          executable_path: null,
          version: null,
          installed: false,
          can_invoke: false,
          mcp_registered: null,
          status: "unknown_status",
          detail: "",
          recommended_fix: null,
        },
      ]).ok,
    ).toBe(false);

    const models = parseLocalModelList([
      { runtime: "Ollama", base_url: "http://127.0.0.1:11434/v1", model: "qwen2.5-coder:7b" },
    ]);
    expect(models.ok).toBe(true);
    if (models.ok) {
      expect(models.value[0]?.baseUrl).toBe("http://127.0.0.1:11434/v1");
    }
    expect(parseLocalModelList([{ runtime: "Ollama", base_url: "", model: "x" }]).ok).toBe(false);
  });
});

describe("StudioClient adapters", () => {
  it("preview client serves clean-room data and unsubscribes cleanly", async () => {
    const client = createPreviewStudioClient();
    const cmds = await client.listCommands();
    expect(cmds.length).toBeGreaterThan(0);

    const received: number[] = [];
    const unsub = client.subscribeStudioEvents((ev) => {
      received.push(ev.seq);
    });
    client.emitPreviewEvent?.({
      seq: 1,
      project_id: "preview-homebrew",
      kind: "project.opened",
      payload: { source: "preview" },
      timestamp_ms: 1000,
    });
    expect(received).toEqual([1]);

    unsub();
    client.emitPreviewEvent?.({
      seq: 2,
      project_id: "preview-homebrew",
      kind: "agent.focus",
      payload: { entity_type: "records", entity_id: "0", summary: "Focus" },
      timestamp_ms: 1001,
    });
    expect(received).toEqual([1]);
  });

  it("Tauri client cleans up listener even if unsubscribed before listen() resolves", async () => {
    let resolveListen: ((unlisten: () => void) => void) | undefined;
    const unlistenSpy = vi.fn();
    const listenSpy = vi.fn(
      () =>
        new Promise<() => void>((resolve) => {
          resolveListen = resolve;
        }),
    );
    const invokeSpy = vi.fn(async () => []);

    const client = createTauriStudioClient({
      invoke: invokeSpy,
      listen: listenSpy,
    });

    const unsub = client.subscribeStudioEvents(vi.fn());
    unsub();
    resolveListen?.(unlistenSpy);
    await Promise.resolve();

    expect(unlistenSpy).toHaveBeenCalledTimes(1);
  });
});
