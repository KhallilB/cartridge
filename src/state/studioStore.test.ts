import { describe, expect, it, vi } from "vitest";
import { buildChatTimeline } from "../chat/model";
import type { StudioClient } from "../ipc/client";
import type {
  EntitySchemasResponse,
  ErrorPayload,
  ProjectSnapshot,
  ProposalSummary,
  StudioEvent,
} from "../ipc/contracts";
import { createStudioStore } from "./studioStore";

function makeSnapshot(headRev = 0): ProjectSnapshot {
  return {
    project: {
      id: "proj-1",
      title: "TEST_ROM",
      base_blob_sha256: "sha-base",
      head_rev: headRev,
      created_at: 100,
    },
    header: {
      platform_id: "gba",
      title: "TEST_ROM",
      game_code: "TST0",
      maker_code: "00",
      version: 0,
      header_checksum_valid: true,
      rom_size: 256,
      sha256: "sha-base",
    },
    head_blob_sha256: `sha-rev-${headRev}`,
    capabilities: [
      { kind: "hex_inspect", available: true, reason: null },
      { kind: "entity_read", available: true, reason: null },
    ],
  };
}

function makeSchemas(rev = 0): EntitySchemasResponse {
  return {
    project_id: "proj-1",
    rev,
    profile_id: "test-profile",
    schemas: [{ id: "records", label: "Records", fields: [] }],
  };
}

function createFakeClient(opts?: {
  layer1Only?: boolean;
  onInvoke?: (name: string, params: Record<string, unknown>) => Promise<unknown>;
}) {
  let listener: ((ev: StudioEvent) => void) | null = null;
  let errorListener: ((err: ErrorPayload) => void) | null = null;
  const unsubSpy = vi.fn(() => {
    listener = null;
    errorListener = null;
  });
  let currentRev = 0;

  const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
    if (opts?.onInvoke) return opts.onInvoke(name, params);
    switch (name) {
      case "project_get":
        return makeSnapshot(currentRev);
      case "entity_schemas":
        if (opts?.layer1Only) {
          throw { code: "CAPABILITY_DENIED", message: "no Layer 2 profile" } satisfies ErrorPayload;
        }
        return makeSchemas(currentRev);
      case "proposal_list":
        return [] satisfies readonly ProposalSummary[];
      default:
        throw { code: "UNKNOWN_COMMAND", message: name } satisfies ErrorPayload;
    }
  });

  const client: StudioClient = {
    mode: "preview",
    listCommands: vi.fn(async () => []),
    invokeCommand,
    subscribeStudioEvents: vi.fn((onEvent, onErr) => {
      listener = onEvent;
      errorListener = onErr ?? null;
      return unsubSpy;
    }),
  };

  return {
    client,
    invokeCommand,
    unsubSpy,
    setRev(rev: number) {
      currentRev = rev;
    },
    emit(ev: StudioEvent) {
      listener?.(ev);
    },
    emitTransportError(err: ErrorPayload) {
      errorListener?.(err);
    },
  };
}

describe("StudioStore", () => {
  it("hydrates initial snapshot, schemas, and proposals on connect", async () => {
    const fake = createFakeClient();
    const store = createStudioStore(fake.client);

    expect(store.getSnapshot().connection.status).toBe("idle");
    await store.connect("proj-1");

    const snap = store.getSnapshot();
    expect(snap.connection.status).toBe("ready");
    if (snap.connection.status === "ready") {
      expect(snap.connection.project.project.title).toBe("TEST_ROM");
      expect(snap.connection.profileId).toBe("test-profile");
      expect(snap.connection.schemas).toHaveLength(1);
    }
    expect(fake.invokeCommand).toHaveBeenCalledWith("project_get", { project_id: "proj-1" });
    expect(fake.invokeCommand).toHaveBeenCalledWith("entity_schemas", { project_id: "proj-1" });
    expect(fake.invokeCommand).toHaveBeenCalledWith("proposal_list", { project_id: "proj-1" });
  });

  it("stays ready in Layer 1 mode when entity_schemas returns CAPABILITY_DENIED", async () => {
    const fake = createFakeClient({ layer1Only: true });
    const store = createStudioStore(fake.client);

    await store.connect("proj-1");
    const snap = store.getSnapshot();
    expect(snap.connection.status).toBe("ready");
    if (snap.connection.status === "ready") {
      expect(snap.connection.profileId).toBeNull();
      expect(snap.connection.schemas).toEqual([]);
    }
  });

  it("suppresses duplicate/out-of-order seq and triggers coalesced snapshot resync on seq gap", async () => {
    const fake = createFakeClient();
    const store = createStudioStore(fake.client);
    await store.connect("proj-1");
    fake.invokeCommand.mockClear();

    fake.emit({
      seq: 1,
      project_id: "proj-1",
      kind: "agent.focus",
      payload: { entity_type: "records", entity_id: "0", summary: "focus 1" },
      timestamp_ms: 100,
    });
    fake.emit({
      seq: 2,
      project_id: "proj-1",
      kind: "agent.focus",
      payload: { entity_type: "records", entity_id: "1", summary: "focus 2" },
      timestamp_ms: 101,
    });
    // Duplicate and older events must be ignored.
    fake.emit({
      seq: 2,
      project_id: "proj-1",
      kind: "agent.focus",
      payload: {},
      timestamp_ms: 102,
    });
    fake.emit({
      seq: 1,
      project_id: "proj-1",
      kind: "agent.focus",
      payload: {},
      timestamp_ms: 103,
    });
    // Other project events must be ignored.
    fake.emit({
      seq: 3,
      project_id: "other-project",
      kind: "revision.committed",
      payload: {},
      timestamp_ms: 104,
    });

    expect(store.getSnapshot().lastSeq).toBe(2);
    expect(store.getSnapshot().activity.map((e) => e.seq)).toEqual([1, 2]);
    expect(fake.invokeCommand).not.toHaveBeenCalled();

    // Gap jump from 2 -> 5 triggers a single coalesced resync updating head_rev.
    fake.setRev(3);
    fake.emit({
      seq: 5,
      project_id: "proj-1",
      kind: "revision.committed",
      payload: { rev: 3 },
      timestamp_ms: 105,
    });
    // Allow microtasks to complete.
    await vi.waitFor(() => {
      const snap = store.getSnapshot();
      expect(snap.connection.status).toBe("ready");
      if (snap.connection.status === "ready") {
        expect(snap.connection.project.project.head_rev).toBe(3);
        expect(snap.connection.resyncing).toBe(false);
      }
    });

    expect(store.getSnapshot().lastSeq).toBe(5);
    expect(store.getSnapshot().activity.map((e) => e.seq)).toEqual([1, 2, 5]);
    const projectGetCalls = fake.invokeCommand.mock.calls.filter(([n]) => n === "project_get");
    expect(projectGetCalls).toHaveLength(1);
  });

  it("enforces bounded activity ring buffer capacity", async () => {
    const fake = createFakeClient();
    const store = createStudioStore(fake.client, { maxActivity: 3 });
    await store.connect("proj-1");

    for (let seq = 1; seq <= 5; seq += 1) {
      fake.emit({
        seq,
        project_id: "proj-1",
        kind: "agent.focus",
        payload: { entity_type: "records", entity_id: String(seq), summary: `focus ${seq}` },
        timestamp_ms: 100 + seq,
      });
    }

    expect(store.getSnapshot().activity.map((e) => e.seq)).toEqual([3, 4, 5]);
  });

  it("keeps earlier activity through a long streamed reply", async () => {
    const fake = createFakeClient();
    const store = createStudioStore(fake.client, { maxActivity: 5 });
    await store.connect("proj-1");
    const send = (seq: number, kind: string, payload: unknown) =>
      fake.emit({ seq, project_id: "proj-1", kind, payload, timestamp_ms: seq });

    send(1, "revision.committed", { rev: 1 });
    send(2, "agent.message", { turn_id: "t1", content: "First answer", done: true });
    for (let i = 0; i < 50; i += 1)
      send(3 + i, "agent.message", { turn_id: "t2", delta: `${i},`, done: false });
    const reply = Array.from({ length: 50 }, (_, i) => `${i},`).join("");

    const { activity, lastSeq } = store.getSnapshot();
    expect(lastSeq).toBe(52);
    expect(buildChatTimeline(activity, [])).toMatchObject([
      { kind: "revision", rev: 1 },
      { kind: "assistant", text: "First answer", done: true },
      { kind: "assistant", text: reply, done: false },
    ]);
  });

  it("keeps the conversation through calls that are refused without end", async () => {
    const fake = createFakeClient();
    const store = createStudioStore(fake.client);
    await store.connect("proj-1");
    let seq = 0;
    const send = (kind: string, payload: unknown) => {
      seq += 1;
      fake.emit({ seq, project_id: "proj-1", kind, payload, timestamp_ms: seq });
    };
    const say = (delta: string) => send("agent.message", { turn_id: "t1", delta, done: false });
    // Cartridge gives every call it refuses in one message the same id.
    const call = { turn_id: "t1", call_id: "t1-call-refused", tool: "entity_get" };
    const start = () => send("agent.tool_call", { ...call, status: "started" });
    const refuse = () =>
      send("agent.tool_call", { ...call, status: "error", code: "OUT_OF_CALLS", message: "None." });

    send("agent.prompt", { turn_id: "t1", text: "Make the first one stronger" });
    say("Looking.");
    for (let i = 0; i < 150; i += 1) {
      start();
      refuse();
    }
    say("No calls left.");
    // Calls that run at once are reported out of turn.
    start();
    start();
    refuse();
    refuse();

    expect(buildChatTimeline(store.getSnapshot().activity, [])).toMatchObject([
      { kind: "prompt", text: "Make the first one stronger" },
      { kind: "assistant", text: "Looking." },
      { kind: "tool", status: "error" },
      { kind: "assistant", text: "No calls left." },
      { kind: "tool", status: "error" },
    ]);
  });

  it("unsubscribes cleanly on disconnect and updates entity selection", async () => {
    const fake = createFakeClient();
    const store = createStudioStore(fake.client);
    const onChange = vi.fn();
    const unsubStore = store.subscribe(onChange);

    await store.connect("proj-1");
    store.selectEntity({ schemaId: "records", entityId: "0", label: "Entry Alpha" });
    expect(store.getSnapshot().selection).toEqual({
      schemaId: "records",
      entityId: "0",
      label: "Entry Alpha",
    });

    store.disconnect();
    expect(fake.unsubSpy).toHaveBeenCalledTimes(1);
    expect(store.getSnapshot().connection.status).toBe("idle");

    unsubStore();
  });

  it("tracks the agent's buttons until the player takes over", async () => {
    const fake = createFakeClient();
    const store = createStudioStore(fake.client);
    await store.connect("proj-1");
    const emit = (seq: number, kind: StudioEvent["kind"], payload: unknown) =>
      fake.emit({ seq, project_id: "proj-1", kind, payload, timestamp_ms: seq });

    emit(1, "emu.takeover", { owner: "agent", previous_owner: "human" });
    emit(2, "emu.input", { keys: 65, source: "agent" });
    expect(store.getSnapshot()).toMatchObject({ emuAgentKeys: 65 });
    emit(3, "emu.takeover", { owner: "human", previous_owner: "agent" });
    expect(store.getSnapshot()).toMatchObject({ emuAgentKeys: 0 });

    // A press reported late must not come back with the next handoff.
    emit(4, "emu.input", { keys: 65, source: "agent" });
    emit(5, "emu.takeover", { owner: "agent", previous_owner: "human" });
    expect(store.getSnapshot()).toMatchObject({ emuAgentKeys: 0 });
  });

  it("keeps the chat and activity history while an agent plays", async () => {
    const fake = createFakeClient();
    const store = createStudioStore(fake.client, { maxActivity: 3 });
    await store.connect("proj-1");
    const prompt = { turn_id: "t1", text: "beat the first gym" };
    fake.emit({
      seq: 1,
      project_id: "proj-1",
      kind: "agent.prompt",
      payload: prompt,
      timestamp_ms: 1,
    });
    for (let seq = 2; seq < 12; seq += 1) {
      const payload = { keys: seq, source: "agent" };
      fake.emit({ seq, project_id: "proj-1", kind: "emu.input", payload, timestamp_ms: seq });
    }
    expect(store.getSnapshot().activity.map((e) => e.kind)).toEqual(["agent.prompt"]);
    expect(store.getSnapshot().lastSeq).toBe(11);
  });

  it("refreshes project state on contiguous mutation events without requiring a seq gap", async () => {
    const fake = createFakeClient();
    const store = createStudioStore(fake.client);
    await store.connect("proj-1");
    fake.invokeCommand.mockClear();

    fake.setRev(1);
    fake.emit({
      seq: 1,
      project_id: "proj-1",
      kind: "revision.committed",
      payload: { rev: 1 },
      timestamp_ms: 200,
    });

    await vi.waitFor(() => {
      const snap = store.getSnapshot();
      expect(snap.connection.status).toBe("ready");
      if (snap.connection.status === "ready") {
        expect(snap.connection.project.project.head_rev).toBe(1);
      }
    });
  });

  it("refreshes the open project's title when it is renamed", async () => {
    const fake = createFakeClient();
    const store = createStudioStore(fake.client);
    await store.connect("proj-1");
    fake.invokeCommand.mockClear();
    const kind = "project.renamed";
    fake.emit({ seq: 1, project_id: "proj-1", kind, payload: {}, timestamp_ms: 200 });
    expect(fake.invokeCommand).toHaveBeenCalledWith("project_get", { project_id: "proj-1" });
  });

  it("retains streamError after transport failure even when snapshot resync succeeds until reconnect", async () => {
    const fake = createFakeClient();
    const store = createStudioStore(fake.client);
    await store.connect("proj-1");

    fake.emitTransportError({ code: "IPC_ERROR", message: "listen failed" });

    await vi.waitFor(() => {
      const snap = store.getSnapshot();
      expect(snap.connection.status).toBe("ready");
      if (snap.connection.status === "ready") {
        expect(snap.connection.resyncing).toBe(false);
      }
    });
    // Snapshot refresh must not mask a broken event subscription as LIVE.
    expect(store.getSnapshot().streamError).toEqual({
      code: "IPC_ERROR",
      message: "listen failed",
    });

    // Explicit reconnect re-attaches subscription and clears streamError.
    await store.reconnect();
    expect(store.getSnapshot().streamError).toBeNull();
  });

  it("does not clear a newer connection's resyncInFlight guard when an obsolete epoch settles", async () => {
    let callCount = 0;
    const resolvers: Array<() => void> = [];
    const fake = createFakeClient({
      onInvoke: async (name) => {
        if (name === "project_get") {
          const idx = callCount++;
          return new Promise((resolve) => {
            resolvers.push(() => resolve(makeSnapshot(idx)));
          });
        }
        if (name === "entity_schemas") return makeSchemas(0);
        return [] satisfies readonly ProposalSummary[];
      },
    });
    const store = createStudioStore(fake.client);

    // Epoch 1 starts pending project_get (resolvers[0]).
    const p1 = store.connect("proj-1");
    // Disconnect and reconnect starts Epoch 2 pending project_get (resolvers[1]).
    store.disconnect();
    const p2 = store.connect("proj-1");

    // Epoch 1 settles while Epoch 2 is still pending — must NOT clear Epoch 2's in-flight guard.
    resolvers[0]?.();
    await p1;

    // Emit a mutation event on Epoch 2: it must coalesce instead of starting a concurrent 3rd fetch.
    fake.emit({
      seq: 1,
      project_id: "proj-1",
      kind: "revision.committed",
      payload: { rev: 2 },
      timestamp_ms: 300,
    });
    expect(callCount).toBe(2);

    // Resolving Epoch 2 triggers the single coalesced follow-up refresh (call #3).
    resolvers[1]?.();
    await p2;
    await vi.waitFor(() => {
      expect(callCount).toBe(3);
    });
    resolvers[2]?.();
  });

  it("waits for a snapshot requested after the call, not one already in flight", async () => {
    let head = 0;
    const releases: Array<() => void> = [];
    const fake = createFakeClient({
      onInvoke: async (name) => {
        if (name === "project_get") {
          const snapshot = makeSnapshot(head);
          await new Promise<void>((resolve) => releases.push(resolve));
          return snapshot;
        }
        return name === "entity_schemas" ? makeSchemas(0) : [];
      },
    });
    const store = createStudioStore(fake.client);
    const headShown = () => {
      const { connection } = store.getSnapshot();
      return connection.status === "ready" ? connection.project.project.head_rev : null;
    };
    const connected = store.connect("proj-1");
    releases[0]?.();
    await connected;

    // The proposal event starts a read of r0, then the commit lands before that read returns.
    fake.emit({
      seq: 1,
      project_id: "proj-1",
      kind: "proposal.created",
      payload: {},
      timestamp_ms: 1,
    });
    head = 1;
    const seen = store.reconnect().then(headShown);
    releases[1]?.();
    await vi.waitFor(() => expect(releases).toHaveLength(3));
    releases[2]?.();
    expect(await seen).toBe(1);
  });

  it("refreshes snapshot once async event subscription finishes establishing", async () => {
    const subscribedCbs: Array<() => void> = [];
    let rev = 0;
    const client: StudioClient = {
      mode: "tauri",
      listCommands: vi.fn(async () => []),
      invokeCommand: vi.fn(async (name) => {
        if (name === "project_get") return makeSnapshot(rev);
        if (name === "entity_schemas") return makeSchemas(rev);
        return [] satisfies readonly ProposalSummary[];
      }),
      subscribeStudioEvents: vi.fn((_onEvent, _onErr, onSubscribed) => {
        if (onSubscribed) subscribedCbs.push(onSubscribed);
        return vi.fn();
      }),
    };
    const store = createStudioStore(client);
    await store.connect("proj-1");
    expect(store.getSnapshot().connection.status).toBe("ready");

    // Backend advances to rev 1 before async Tauri listen() resolves.
    rev = 1;
    subscribedCbs[0]?.();

    await vi.waitFor(() => {
      const snap = store.getSnapshot();
      expect(snap.connection.status).toBe("ready");
      if (snap.connection.status === "ready") {
        expect(snap.connection.project.project.head_rev).toBe(1);
      }
    });
  });

  it("caches agent.focus without replacing manual selection, also while following, and clears on project switch", async () => {
    const fake = createFakeClient();
    const store = createStudioStore(fake.client);
    await store.connect("proj-1");

    const manual = { schemaId: "records", entityId: "rec-manual", label: "Manual" };
    store.selectEntity(manual);

    fake.emit({
      seq: 1,
      project_id: "proj-1",
      kind: "agent.focus",
      payload: { entity_type: "records", entity_id: "rec-a", summary: "Record A" },
      timestamp_ms: 1000,
    });
    expect(store.getSnapshot().selection).toEqual(manual);
    expect(store.getSnapshot().agentFocus?.entityId).toBe("rec-a");

    store.setFollowAgent(true);
    expect(store.getSnapshot().selection).toEqual(manual);

    fake.emit({
      seq: 2,
      project_id: "proj-1",
      kind: "agent.focus",
      payload: { entity_type: "records", entity_id: "rec-b", summary: "Record B" },
      timestamp_ms: 2000,
    });
    // It may be on a map, which only the app finds out.
    expect(store.getSnapshot().agentFocus?.entityId).toBe("rec-b");
    expect(store.getSnapshot().selection).toEqual(manual);

    // Switching projects clears cached focus and selection.
    await store.connect("proj-2");
    expect(store.getSnapshot().agentFocus).toBeNull();
    expect(store.getSnapshot().selection).toBeNull();
  });

  async function followed(canFollow = () => true) {
    const fake = createFakeClient();
    const store = createStudioStore(fake.client, { canFollow });
    await store.connect("proj-1");
    store.setFollowAgent(true);
    const send = (seq: number, kind: string, payload: unknown) =>
      fake.emit({ seq, project_id: "proj-1", kind, payload, timestamp_ms: seq });
    return { store, send };
  }

  it("never takes the agent's note as a record's name, and keeps a name it has", async () => {
    const { store, send } = await followed();
    const focus = { entity_type: "records", entity_id: "rec-a", summary: "Too strong for room 2" };
    send(1, "agent.focus", focus);
    store.selectForAgent({ schemaId: "records", entityId: "rec-a" });
    expect(store.getSnapshot().selection?.label).toBeNull();
    expect(store.getSnapshot().agentFocus?.summary).toBe("Too strong for room 2");

    const named = { schemaId: "records", entityId: "rec-a", label: "Moss Guard" };
    store.selectEntity(named);
    store.selectForAgent({ schemaId: "records", entityId: "rec-a" });
    expect(store.getSnapshot().selection).toEqual(named);
  });

  it("takes the pane an agent points to, and its record, while following", async () => {
    const { store, send } = await followed();
    send(1, "ui.navigate", { pane: "map", entity_type: null, entity_id: null });
    expect(store.getSnapshot().agentPane).toEqual({ tool: "map", record: null, seq: 1 });
    expect(store.getSnapshot().selection).toBeNull();

    send(2, "ui.navigate", { pane: "records", entity_type: "records", entity_id: "rec-a" });
    expect(store.getSnapshot().agentPane).toMatchObject({ tool: "entities", seq: 2 });
    const selection = { schemaId: "records", entityId: "rec-a", label: null };
    expect(store.getSnapshot().selection).toEqual(selection);

    // The same event again, and an older one.
    send(2, "ui.navigate", { pane: "bytes" });
    send(1, "ui.navigate", { pane: "bytes" });
    expect(store.getSnapshot().agentPane).toMatchObject({ tool: "entities", seq: 2 });
  });

  it("leaves the pane and record alone when it isn't following, or can't", async () => {
    let canFollow = false;
    const { store, send } = await followed(() => canFollow);
    const target = { pane: "records", entity_type: "records", entity_id: "rec-a" };
    send(1, "ui.navigate", target);
    canFollow = true;
    store.setFollowAgent(false);
    send(2, "ui.navigate", target);
    store.setFollowAgent(true);
    expect(store.getSnapshot()).toMatchObject({ agentPane: null, selection: null });

    send(3, "ui.navigate", { pane: "map" });
    store.setFollowAgent(false);
    store.setFollowAgent(true);
    expect(store.getSnapshot().agentPane).toBeNull();
  });

  it.each([
    null,
    "map",
    {},
    { pane: "entities" },
    { pane: "constructor" },
    { pane: "records", entity_type: "records" },
    { pane: "records", entity_type: "records", entity_id: 4 },
    { pane: "map", entity_type: "records", entity_id: "rec-a" },
  ])("ignores a pane it can't read: %j", async (payload) => {
    const { store, send } = await followed();
    send(1, "ui.navigate", payload);
    expect(store.getSnapshot()).toMatchObject({ lastSeq: 1, agentPane: null, selection: null });
  });
});
