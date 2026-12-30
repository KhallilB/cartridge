import { describe, expect, it, vi } from "vitest";
import { parseRecordView } from "../outcome/model";
import { createPreviewStudioClient, createTauriStudioClient } from "./client";
import {
  parseAgentStatus,
  parseAgentTurnReply,
  parseCheckpointListResponse,
  parseCheckpointPinnedEvent,
  parseCheckpointRecord,
  parseCliAgent,
  parseCommandMetaList,
  parseEntitySchemasResponse,
  parseEntitySearchResponse,
  parseErrorPayload,
  parsePlanUsage,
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

  it("reads how a field is shown, and a schema that doesn't say", () => {
    const parse = (field: object) => {
      const base = { name: "kind", label: "Kind", field_type: { kind: "u8" } };
      const constraints = { min: 0, max: 3, readonly: false };
      const fields = [{ ...base, constraints, ...field }];
      const schemas = [{ id: "enemies", label: "Enemies", fields }];
      const res = parseEntitySchemasResponse({
        project_id: "p1",
        rev: 0,
        profile_id: "g",
        schemas,
      });
      return res.ok ? res.value.schemas[0]?.fields[0] : res.error;
    };
    const signed = {
      field_type: { kind: "i8" },
      constraints: { min: -20, max: 20, readonly: false },
    };
    expect(parse(signed)).toMatchObject(signed);
    const display = {
      short_label: "Kind",
      group: "In battle",
      member: 0,
      names: "kinds",
      picture: null,
      technical: false,
    };
    const door = { kind: "entity_ref", target_schema: "doors" };

    expect(parse({ display })).toMatchObject({ display });
    expect(parse({})).toMatchObject({ name: "kind" });
    expect(parse({ field_type: door })).toMatchObject({ field_type: door });
    expect(parse({ display: { ...display, member: -1 } })).toBe("invalid FieldDisplay");
    expect(parse({ field_type: { kind: "entity_ref" } })).toBe("invalid entity_ref FieldType");
  });

  it("parses I32, ScaledInt, Bitset, List (depth cap 1), FieldDisplay extensions, and MemberSchema", () => {
    const parseSchemas = (schemas: unknown[]) =>
      parseEntitySchemasResponse({ project_id: "p1", rev: 0, profile_id: "crew", schemas });

    const field = (name: string, field_type: unknown, display?: unknown) => ({
      name,
      label: name,
      field_type,
      constraints: { min: null, max: null, readonly: false },
      ...(display ? { display } : {}),
    });

    const valid = parseSchemas([
      {
        id: "squads",
        label: "Squads",
        members: {
          label: "Crew",
          item_label: "Member",
          min_count: 1,
          max_count: 4,
          count_field: "crew_size",
          order_field: "crew_order",
          new_slot_sentinel: 255,
          groups: ["Basics", "Skills", "Strength"],
          can_add: false,
          can_remove: false,
          can_reorder: false,
          resize_reason: "Fixed crew size in this layout.",
        },
        fields: [
          field("balance", { kind: "i32" }),
          field(
            "strength",
            { kind: "scaled_int", storage: "u16", raw_max: 255, display_max: 31 },
            {
              short_label: "Strength",
              group: "Crew",
              member: 0,
              member_group: "Strength",
              names: null,
              picture: null,
              link_schema: null,
              technical: false,
            },
          ),
          field("certs", {
            kind: "bitset",
            bits: [
              { bit: 0, label: "Helm", description: "Can steer" },
              { bit: 1, label: "Engine" },
            ],
            min_selected: 1,
            max_selected: 2,
          }),
          field(
            "skills",
            {
              kind: "list",
              item_type: { kind: "u16" },
              item_constraints: { min: 1, max: 350, readonly: false },
              min_len: 1,
              max_len: 4,
              empty_value: { kind: "u16", value: 0 },
              gapless: true,
              unique: false,
            },
            {
              short_label: "Skills",
              group: "Crew",
              member: 0,
              member_group: "Skills",
              names: "skills",
              picture: null,
              link_schema: "skills",
              technical: false,
            },
          ),
        ],
      },
    ]);
    expect(valid.ok).toBe(true);
    if (valid.ok) {
      const schema = valid.value.schemas[0];
      expect(schema?.members?.groups).toEqual(["Basics", "Skills", "Strength"]);
      expect(schema?.fields[1]?.display?.member_group).toBe("Strength");
      expect(schema?.fields[3]?.display?.link_schema).toBe("skills");
    }

    // Reject nested list > depth 1.
    const nested = parseSchemas([
      {
        id: "bad",
        label: "Bad",
        fields: [
          field("nested", {
            kind: "list",
            item_type: {
              kind: "list",
              item_type: { kind: "u8" },
              item_constraints: { min: 0, max: 10, readonly: false },
              min_len: 0,
              max_len: 2,
            },
            item_constraints: { min: null, max: null, readonly: false },
            min_len: 0,
            max_len: 2,
          }),
        ],
      },
    ]);
    expect(nested.ok).toBe(false);

    // Reject invalid scaled_int (display_max > raw_max) and bitset (bit > 31).
    expect(
      parseSchemas([
        {
          id: "bad-scaled",
          label: "Bad",
          fields: [field("s", { kind: "scaled_int", storage: "u8", raw_max: 10, display_max: 20 })],
        },
      ]).ok,
    ).toBe(false);
    expect(
      parseSchemas([
        {
          id: "bad-bit",
          label: "Bad",
          fields: [field("b", { kind: "bitset", bits: [{ bit: 32, label: "Too high" }] })],
        },
      ]).ok,
    ).toBe(false);
  });

  it("reads a record view and refuses a malformed part of it", () => {
    const view = {
      record: {
        schema_id: "enemies",
        id: "1",
        fields: { kind: { kind: "u8", value: 1 }, door: { kind: "entity_ref", value: "7" } },
      },
      names: { kind: "Beast" },
      limits: { kind: { min: 0, max: 1, reason: "Only two kinds" } },
      outcome: {
        main: {
          picture: { set: "enemies", id: 1, label: "Beast", field: "kind" },
          title: { text: "BEAST", field: "kind", label: null },
          details: [{ text: "8", field: null, label: "Level" }],
        },
        members: [],
      },
    };
    expect(parseRecordView(view)).toEqual({ ok: true, value: view });
    expect(parseRecordView({ ...view, outcome: null }).ok).toBe(true);

    const caps = {
      can_add: false,
      can_remove: false,
      can_reorder: false,
      resize_reason: "Shared list cannot be copied when free space is full.",
    };
    const withCaps = parseRecordView({ ...view, member_capabilities: caps });
    expect(withCaps).toEqual({ ok: true, value: { ...view, member_capabilities: caps } });
    const withoutCaps = parseRecordView({ ...view, member_capabilities: null });
    expect(withoutCaps).toEqual({ ok: true, value: view });

    const bad = [
      { names: { kind: 1 } },
      { limits: { kind: { min: "0", max: 1, reason: null } } },
      { outcome: { ...view.outcome, members: [{ picture: null, title: "BEAST", details: [] }] } },
      { member_capabilities: { can_add: "no", can_remove: false, can_reorder: false } },
      {
        member_capabilities: {
          can_add: false,
          can_remove: false,
          can_reorder: false,
          resize_reason: 42,
        },
      },
    ];
    for (const part of bad) expect(parseRecordView({ ...view, ...part }).ok).toBe(false);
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

describe("agent programs", () => {
  const agent = (state: unknown, kind = "codex") => ({ kind, state, models: [] });

  it("reads each state an agent can be in, and refuses agy or a state it doesn't know", () => {
    const looked = [
      {
        kind: "claude_code",
        state: { status: "ready", billing: "api_key", sign_in_ends: "2001-02-03T04:05:06Z" },
        models: [
          {
            id: "made-up",
            name: "Made Up",
            is_default: true,
            efforts: ["none", "xhigh"],
            default_effort: "xhigh",
          },
        ],
      },
      agent({ status: "ready", billing: { other: "made-up-cloud" }, sign_in_ends: null }),
      agent({ status: "unusable", reason: "Too old." }),
      agent({ status: "signed_out" }),
      agent({ status: "not_found" }),
      agent({ status: "helper_missing" }),
    ].map(parseCliAgent);
    expect(looked.map((one) => one.ok && one.value.state)).toEqual([
      { status: "ready", billing: "api_key", signInEnds: "2001-02-03T04:05:06Z" },
      { status: "ready", billing: "other", signInEnds: null },
      { status: "unusable", reason: "Too old." },
      { status: "signed_out" },
      { status: "not_found" },
      { status: "helper_missing" },
    ]);
    expect(looked[0]?.ok && looked[0].value.models).toEqual([
      {
        id: "made-up",
        name: "Made Up",
        isDefault: true,
        efforts: ["none", "xhigh"],
        defaultEffort: "xhigh",
      },
    ]);
    for (const wrong of [agent({ status: "signed_out" }, "agy"), agent({ status: "asleep" })]) {
      expect(parseCliAgent(wrong).ok).toBe(false);
    }
  });

  it("says which agent program the chat uses", () => {
    const status = { configured: true, model: null, has_key: false, cli: "codex" };
    expect(parseAgentStatus(status)).toMatchObject({
      ok: true,
      value: { cli: "codex", effort: null },
    });
  });

  it("reads the saved effort, and refuses a level it doesn't know wherever it stands", () => {
    const status = { configured: true, model: null, has_key: false, cli: "codex" };
    expect(parseAgentStatus({ ...status, effort: "max" })).toMatchObject({
      ok: true,
      value: { effort: "max" },
    });
    expect(parseAgentStatus({ ...status, effort: "ultra" }).ok).toBe(false);

    const model = { id: "made-up", name: "Made Up", is_default: true };
    const reads = (levels: Record<string, unknown>) =>
      parseCliAgent({ ...agent({ status: "signed_out" }), models: [{ ...model, ...levels }] }).ok;
    expect(reads({ efforts: [], default_effort: null })).toBe(true);
    expect(reads({ efforts: ["low", "ultra"], default_effort: null })).toBe(false);
    expect(reads({ efforts: ["low"], default_effort: "ultra" })).toBe(false);
    expect(reads({ default_effort: null })).toBe(false);
  });
});

describe("usage", () => {
  const limit = { minutes: 300, model: null, used_percent: 41, resets_at: 1_000 };
  const read = { minutes: 300, model: null, usedPercent: 41, resetsAt: 1_000 };
  const broken = [
    { ...limit, used_percent: "41" },
    { ...limit, used_percent: -1 },
    { ...limit, minutes: 1.5 },
    { ...limit, resets_at: undefined },
    { ...limit, model: " " },
    null,
  ];

  it("reads how much of a plan is used, and refuses what it can't be sure of", () => {
    const scoped = { minutes: null, model: "Made Up", used_percent: 104, resets_at: null };
    expect(parsePlanUsage({ status: "limits", limits: [limit, scoped] })).toEqual({
      ok: true,
      value: {
        status: "limits",
        limits: [read, { minutes: null, model: "Made Up", usedPercent: 104, resetsAt: null }],
      },
    });
    for (const status of ["no_plan_limit", "not_available"]) {
      expect(parsePlanUsage({ status })).toEqual({ ok: true, value: { status } });
    }
    for (const wrong of [
      { status: "made_up", limits: [limit] },
      { status: "limits" },
      ...broken.map((one) => ({ status: "limits", limits: [one] })),
    ]) {
      expect(parsePlanUsage(wrong).ok, JSON.stringify(wrong)).toBe(false);
    }
  });

  it("reads a reply's usage, and keeps the reply when it can't", () => {
    const reply = { turn_id: "t1", content: "Done", tool_calls: 0 };
    const usageOf = (usage: unknown) => {
      const parsed = parseAgentTurnReply({ ...reply, usage });
      expect(parsed).toMatchObject({ ok: true, value: reply });
      return parsed.ok ? parsed.value.usage : null;
    };
    const tokens = { used: 5_000, window: 200_000 };
    expect(usageOf({ limits: [limit], tokens })).toEqual({ limits: [read], tokens });
    const unsized = { used: 5_000, window: null };
    expect(usageOf({ limits: [], tokens: unsized })).toEqual({ limits: [], tokens: unsized });
    expect(usageOf({ limits: [], tokens: null })).toEqual({ limits: [], tokens: null });
    for (const wrong of [
      undefined,
      { limits: [] },
      { limits: [], tokens: { used: -1, window: null } },
      { limits: [], tokens: { used: 1 } },
      { limits: broken, tokens: null },
    ]) {
      expect(usageOf(wrong), JSON.stringify(wrong)).toBeUndefined();
    }
  });
});
