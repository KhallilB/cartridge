import type { EntityRecord, FieldValue } from "../inspector/model";
import type { AgentAccess, StudioClient } from "../ipc/client";
import { previewMadeUp } from "../ipc/madeUpPatrols";
import type {
  AgentStatus,
  CapabilityDescriptor,
  CheckpointRecord,
  EntitySchema,
  ProposalSummary,
  StudioEvent,
} from "../ipc/types";
import { refKey } from "../map/look";
import { fakeMapItems, fakeMapLook, fakeMapRecord, fakePeople } from "./fakeMaps";
import { pictureReply } from "./fakePictures";

export const FAKE_PROJECT_ID = "fake-dungeon";
const ROM_SIZE = 8192;
const ENEMY_BASE = 0x200;
const ENEMY_STRIDE = 16;

const int = (name: string, label: string, kind: "u8" | "u16", min: number, max: number) => ({
  name,
  label,
  field_type: { kind },
  constraints: { min, max, readonly: false },
});

const KINDS = ["Guard", "Beast", "Guard"];
/** As the runtime lists them: a name used twice carries its number. */
const KIND_NAMES = KINDS.map((name, value) => ({
  value,
  name: KINDS.indexOf(name) === KINDS.lastIndexOf(name) ? name : `${name} (${value})`,
}));

/** Clean-room homebrew data: no retail names, offsets or art. */
const SCHEMAS: readonly EntitySchema[] = [
  {
    id: "enemies",
    label: "Enemies",
    fields: [
      {
        name: "name",
        label: "Name",
        field_type: { kind: "text", max_len: 12 },
        constraints: { min: null, max: null, readonly: false },
      },
      {
        ...int("kind", "Kind", "u8", 0, 255),
        display: {
          short_label: null,
          group: null,
          member: null,
          names: "enemy_kinds",
          picture: null,
          technical: false,
        },
      },
      int("level", "Level", "u8", 1, 100),
      int("hp", "Hit points", "u16", 1, 999),
    ],
  },
  {
    id: "people",
    label: "People",
    fields: [
      int("x", "Across", "u8", 0, 11),
      int("y", "Down", "u8", 0, 7),
      int("sight", "Sight", "u8", 0, 9),
      {
        name: "badge",
        label: "Badge",
        field_type: { kind: "bytes", len: 2 },
        constraints: { min: null, max: null, readonly: false },
      },
    ],
  },
  {
    id: "rooms",
    label: "Rooms",
    fields: [int("light", "Light level", "u8", 0, 15)],
  },
];

const schemaOf = (id: string) => SCHEMAS.find((schema) => schema.id === id);

const ENEMIES = ["Moss Guard", "Lantern Bat", "Clay Knight", "Tide Priest", "Ash Hound"];
const ROOMS = ["Entry Hall", "Flooded Stair", "Kiln"];

type World = ReadonlyMap<string, EntityRecord>;
const keyOf = (schemaId: string, entityId: string) => `${schemaId}#${entityId}`;

function firstWorld(): World {
  const world = new Map<string, EntityRecord>();
  ENEMIES.forEach((name, i) => {
    const fields: Record<string, FieldValue> = {
      name: { kind: "text", value: name },
      kind: { kind: "u8", value: i % KINDS.length },
      level: { kind: "u8", value: 8 + i * 3 },
      hp: { kind: "u16", value: 40 + i * 25 },
    };
    world.set(keyOf("enemies", `${i}`), { schema_id: "enemies", id: `${i}`, fields });
  });
  ROOMS.forEach((_, i) => {
    const fields: Record<string, FieldValue> = { light: { kind: "u8", value: 4 + i } };
    world.set(keyOf("rooms", `${i}`), { schema_id: "rooms", id: `${i}`, fields });
  });
  for (const { x, y, reach, record } of fakePeople) {
    const u8 = (value: number): FieldValue => ({ kind: "u8", value });
    const badge: FieldValue = { kind: "bytes", value: [1, 2] };
    const fields = { x: u8(x), y: u8(y), sight: u8(reach?.squares ?? 0), badge };
    world.set(keyOf(record.schema_id, record.id), { ...record, fields });
  }
  return world;
}

/** Someone who looks out for you has a fight, which only some of them say. */
const personView = (record: EntityRecord) => {
  const { x, y, sight } = record.fields;
  const mark = fakePeople.find(({ record: { id } }) => id === record.id);
  const isLost = !mark?.linked && Number(sight?.value) > 0;
  const square = { x: Number(x?.value), y: Number(y?.value) };
  const at = { x_field: "x", y_field: "y", reach_field: "sight" };
  const squares = Number(sight?.value);
  const reach = squares > 0 && mark?.reach ? { ...mark.reach, squares } : null;
  const place = { map: mark?.map, map_name: mark?.map_name, ...square, ...at, reach };
  return {
    record,
    names: {},
    limits: {},
    outcome: {
      main: { picture: null, title: { text: mark?.name ?? "", field: null }, details: [] },
      members: [],
      place,
      ...(mark?.linked && { linked: mark.linked }),
      ...(isLost && { link_problem: "This person's fight can't be read" }),
    },
  };
};

/** Pictured by kind, so a change of level keeps the same picture. */
const pictureOf = ({ fields }: EntityRecord) => {
  const id = Number(fields.kind?.value);
  const label = KINDS[id];
  return label ? { set: "enemies", id, label, field: null } : null;
};

const namesOf = ({ fields }: EntityRecord): Readonly<Record<string, string>> => {
  const kind = KINDS[Number(fields.kind?.value)];
  return kind ? { kind } : {};
};

const enemyView = (record: EntityRecord) => ({
  record,
  names: namesOf(record),
  limits: {},
  outcome:
    record.schema_id !== "enemies"
      ? null
      : {
          main: {
            picture: pictureOf(record),
            title: {
              text: `${namesOf(record).kind?.toUpperCase()} ${labelOf(record)}`,
              field: "kind",
            },
            details: [{ text: `Lv ${record.fields.level?.value}`, field: "level" }],
          },
          members: [],
        },
});

const labelOf = ({ schema_id, id, fields }: EntityRecord) =>
  schema_id === "rooms"
    ? (ROOMS[Number(id)] ?? id)
    : String(fields.name?.value ?? fakePeople.find(({ record }) => record.id === id)?.name ?? id);

/** Where a level is. Only enemies have their numbers in the made-up game itself. */
const levelOffset = (entityId: string) => ENEMY_BASE + (Number(entityId) || 0) * ENEMY_STRIDE;

function romOf(world: World): Uint8Array {
  const rom = Uint8Array.from({ length: ROM_SIZE }, (_, i) => (i * 31) & 0xff);
  for (const { schema_id, id, fields } of world.values()) {
    if (schema_id !== "enemies") continue;
    const hp = Number(fields.hp?.value ?? 0);
    rom.set([Number(fields.level?.value ?? 0), 0, hp & 0xff, hp >> 8], levelOffset(id));
  }
  return rom;
}

export interface FakeStudioOptions {
  readonly mode?: StudioClient["mode"];
  /** Pause between streamed events; 0 keeps tests instant. */
  readonly delayMs?: number;
  readonly configured?: boolean;
  readonly capabilities?: readonly CapabilityDescriptor[];
}

const CAPABILITIES: readonly CapabilityDescriptor[] = [
  { kind: "hex_inspect", available: true, reason: null },
  { kind: "byte_diff", available: true, reason: null },
  { kind: "entity_read", available: true, reason: null },
  { kind: "entity_edit", available: true, reason: null },
  { kind: "map_view", available: false, reason: "this game has no map adapter" },
  { kind: "patch_export", available: true, reason: null },
  { kind: "playtest", available: true, reason: null },
];

/** In-memory stand-in for the Rust runtime: same commands, payload shapes and error codes. */
export function createFakeStudio(options: FakeStudioOptions = {}) {
  const { mode = "preview", delayMs = 0, capabilities = CAPABILITIES } = options;
  const listeners = new Set<(event: StudioEvent) => void>();
  const worlds: World[] = [firstWorld()];
  const proposals = new Map<string, ProposalSummary>();
  const checkpoints: CheckpointRecord[] = [];
  const calls: [string, Record<string, unknown>][] = [];
  const prompts: string[] = [];
  let seq = 0;
  let turn = 0;
  let cancelled = false;
  const emu = { rev: null as number | null, frame: 0, paused: false, speed: 1 };
  let agentStatus: AgentStatus = {
    configured: options.configured ?? true,
    provider: "open_ai_compatible",
    model: options.configured === false ? null : "local-model",
    base_url: "http://127.0.0.1:11434/v1",
    has_key: false,
    cli: null,
    effort: null,
  };

  const head = () => worlds.length - 1;
  const now = () => Math.floor(Date.now() / 1000);
  const fail = (code: string, message: string): never => {
    throw { code, message };
  };
  const at = (rev: unknown): World =>
    worlds[typeof rev === "number" ? rev : head()] ?? fail("NOT_FOUND", "no such revision");

  const emit = (kind: string, payload: unknown) => {
    seq += 1;
    const event = { seq, project_id: FAKE_PROJECT_ID, kind, payload, timestamp_ms: Date.now() };
    for (const listener of listeners) listener(event);
  };

  const commit = (world: World, summary: string) => {
    worlds.push(world);
    emit("revision.committed", { project_id: FAKE_PROJECT_ID, rev: head(), summary });
    return { project_id: FAKE_PROJECT_ID, rev: head() };
  };

  const stage = (
    id: string,
    patch: unknown,
    expected: number,
    requestId: unknown,
  ): ProposalSummary => {
    const proposal: ProposalSummary = {
      id,
      project_id: FAKE_PROJECT_ID,
      request_id: String(requestId ?? `req-${id}`),
      expected_revision: expected,
      patch_json: JSON.stringify(patch),
      status: "pending",
      reject_reason: null,
      expires_at: now() + 900,
      created_at: now(),
    };
    proposals.set(id, proposal);
    emit("proposal.created", proposal);
    return proposal;
  };

  const emulatorStatus = () => ({
    project_id: emu.rev === null ? null : FAKE_PROJECT_ID,
    loaded_rev: emu.rev,
    loaded_artifact_sha256: emu.rev === null ? null : `sha-${emu.rev}`,
    core_version: emu.rev === null ? null : "fake",
    frame: emu.frame,
    paused: emu.paused,
    speed: emu.speed,
    keys: 0,
  });

  const snapshot = () => ({
    project: {
      id: FAKE_PROJECT_ID,
      title: "Lantern Keep",
      base_blob_sha256: "sha-0",
      head_rev: head(),
      created_at: 1_760_000_000,
    },
    header: {
      platform_id: "gba",
      title: "LANTERNKEEP",
      game_code: "CHB0",
      maker_code: "00",
      version: 0,
      header_checksum_valid: true,
      rom_size: ROM_SIZE,
      sha256: "sha-0",
    },
    head_blob_sha256: `sha-${head()}`,
    capabilities,
  });

  const settle = (id: unknown, status: string, reason: unknown = null) => {
    const found = proposals.get(String(id)) ?? fail("NOT_FOUND", "no such proposal");
    if (found.status !== "pending") fail("PROPOSAL_CONSUMED", `already ${found.status}`);
    const next = { ...found, status, reject_reason: reason === null ? null : String(reason) };
    proposals.set(found.id, next);
    return next;
  };

  const handlers: Record<string, (p: Record<string, unknown>) => unknown> = {
    project_get: snapshot,
    project_open: snapshot,
    project_list: () => [snapshot().project],
    entity_schemas: () => ({
      project_id: FAKE_PROJECT_ID,
      rev: head(),
      profile_id: "lantern-keep",
      schemas: SCHEMAS,
    }),
    proposal_list: () => [...proposals.values()],
    entity_search: (p) => {
      const query = String(p.query ?? "").toLowerCase();
      const records = () => [...at(p.rev).values()].filter((r) => r.schema_id === p.schema_id);
      const listed =
        p.schema_id === "maps"
          ? fakeMapItems
          : records().map((r) => ({ id: r.id, label: labelOf(r) }));
      const items = listed.filter(({ id, label }) =>
        [label, id].some((text) => text.toLowerCase().includes(query)),
      );
      return {
        project_id: FAKE_PROJECT_ID,
        rev: p.rev ?? head(),
        schema_id: p.schema_id,
        items,
        total: items.length,
        offset: 0,
        limit: Number(p.limit ?? 50),
        truncated: false,
        next_offset: null,
      };
    },
    map_look: (p) => {
      const found = fakeMapLook(p.map_id) ?? fail("NOT_FOUND", "no such map");
      // Some tests ask for a version that was never saved, where nobody has moved.
      const world = worlds[Number(p.rev ?? head())];
      const marks = found.marks.map((mark) => {
        const { x, y, sight } = (mark.record && world?.get(refKey(mark.record))?.fields) ?? {};
        if (!x || !y) return mark;
        const squares = Number(sight?.value);
        const reach = squares > 0 && mark.reach ? { ...mark.reach, squares } : undefined;
        return { ...mark, x: Number(x.value), y: Number(y.value), reach };
      });
      const [x, y] = [Number(p.x ?? 0), Number(p.y ?? 0)];
      const width = Number(p.width ?? found.width - x);
      const height = Number(p.height ?? found.height - y);
      const isIn = (at: { x: number; y: number }) =>
        at.x >= x && at.y >= y && at.x < x + width && at.y < y + height;
      const rows = found.rows.slice(y, y + height).map((row) => row.slice(x, x + width));
      const look = { ...found, rows, marks: marks.filter(isIn) };
      const window = { x, y, width, height };
      return { project_id: FAKE_PROJECT_ID, rev: p.rev ?? head(), look, window };
    },
    entity_get: (p) => {
      if (p.schema_id === "maps") {
        const record = fakeMapRecord(p.entity_id) ?? fail("NOT_FOUND", "no such map");
        return { project_id: FAKE_PROJECT_ID, rev: p.rev ?? head(), record, names: {}, limits: {} };
      }
      const key = keyOf(String(p.schema_id), String(p.entity_id));
      const record = at(p.rev).get(key) ?? fail("NOT_FOUND", "no such entity");
      const rev = p.rev ?? head();
      return { project_id: FAKE_PROJECT_ID, rev, record, names: namesOf(record), limits: {} };
    },
    change_preview: (p) => {
      const world = at(p.rev);
      const find = (schemaId: string, id: string) =>
        world.get(keyOf(schemaId, id)) ?? fail("NOT_FOUND", "no such entity");
      const view = (record: unknown) => enemyView(record as EntityRecord);
      const records = previewMadeUp(p.edits, find, (id) =>
        id === "people"
          ? { view: (record) => personView(record as EntityRecord), schema: schemaOf(id) }
          : { view, schema: schemaOf(id) },
      );
      return { project_id: FAKE_PROJECT_ID, rev: p.rev ?? head(), records };
    },
    entity_get_batch: (p) => {
      const ids = p.entity_ids as string[];
      const records = ids.flatMap((id) => at(p.rev).get(keyOf(String(p.schema_id), id)) ?? []);
      const rev = p.rev ?? head();
      return { project_id: FAKE_PROJECT_ID, rev, records, names: records.map(namesOf) };
    },
    entity_names: (p) =>
      p.list === "enemy_kinds"
        ? { project_id: FAKE_PROJECT_ID, rev: p.rev ?? head(), list: p.list, names: KIND_NAMES }
        : fail("INVALID_PARAMS", "no such name list"),
    entity_propose: (p) =>
      stage(
        `prop-${proposals.size + 1}`,
        {
          kind: "byte_patches",
          schema_id: p.schema_id,
          entity_id: p.entity_id,
          fields: p.fields,
          patches: [{ offset: levelOffset(String(p.entity_id)), bytes: [0] }],
        },
        Number(p.expected_revision),
        p.request_id,
      ),
    entity_batch_propose: (p) =>
      stage(
        `prop-${proposals.size + 1}`,
        {
          kind: "byte_patches",
          edits: (p.edits as { schema_id: string; entity_id: string; fields: unknown }[]).map(
            ({ schema_id, entity_id, fields }) => ({ schema_id, id: entity_id, changes: fields }),
          ),
          patches: [{ offset: 0, bytes: [0] }],
        },
        Number(p.expected_revision),
        p.request_id,
      ),
    changes_revert_propose: (p) =>
      stage(
        String(p.id),
        { kind: "revert_to_revision", target_revision: p.target_revision },
        Number(p.expected_revision),
        p.request_id,
      ),
    changes_commit: (p) => {
      const found = proposals.get(String(p.proposal_id)) ?? fail("NOT_FOUND", "no such proposal");
      if (found.expected_revision !== head()) fail("REVISION_CONFLICT", "the game moved on");
      settle(found.id, "committed");
      const summary = `proposal:${found.id}`;
      const patch = JSON.parse(found.patch_json);
      if (patch.kind === "revert_to_revision") return commit(at(patch.target_revision), summary);
      const world = new Map(at(head()));
      const one = { schema_id: patch.schema_id, id: patch.entity_id, changes: patch.fields };
      for (const { schema_id, id, changes: fields } of patch.edits ?? [one]) {
        const key = keyOf(schema_id, id);
        const before = world.get(key) ?? fail("NOT_FOUND", "no such entity");
        world.set(key, { ...before, fields: { ...before.fields, ...fields } });
      }
      return commit(world, summary);
    },
    changes_reject: (p) => {
      const next = settle(p.proposal_id, "rejected", p.reason);
      emit("proposal.rejected", next);
      return next;
    },
    checkpoint_list: (p) => ({
      project_id: FAKE_PROJECT_ID,
      items: [...checkpoints].reverse(),
      total: checkpoints.length,
      offset: 0,
      limit: Number(p.limit),
      truncated: false,
      next_offset: null,
    }),
    checkpoint_pin: (p) => {
      const record: CheckpointRecord = {
        id: `chk-${checkpoints.length + 1}`,
        project_id: FAKE_PROJECT_ID,
        rev: Number(p.rev),
        label: String(p.label),
        kind: "manual",
        summary: "",
        blob_sha256: `sha-${p.rev}`,
        created_at: now(),
      };
      checkpoints.push(record);
      emit("checkpoint.pinned", record);
      return record;
    },
    checkpoint_rewind: (p) => {
      const found =
        checkpoints.find((c) => c.id === p.checkpoint_id) ??
        fail("NOT_FOUND", "no such checkpoint");
      return commit(at(found.rev), `Rewind to checkpoint: ${found.label}`);
    },
    rom_read_region: (p) => {
      const from = Number(p.offset);
      const bytes = [...romOf(at(p.rev)).slice(from, from + Number(p.len))];
      return { rev: p.rev ?? head(), offset: from, len: bytes.length, bytes };
    },
    rom_diff: (p) => {
      const [before, after] = [romOf(at(p.from_rev)), romOf(at(p.to_rev))];
      const hunks = [...before.keys()]
        .filter((i) => i >= Number(p.start_offset) && before[i] !== after[i])
        .map((i) => ({ offset: i, base_bytes: [before[i]], new_bytes: [after[i]] }));
      return { hunks, total_hunks: hunks.length, next_offset: null };
    },
    emu_capture_frame: () =>
      emu.rev === null
        ? fail("EMULATOR_NOT_LOADED", "no game")
        : { status: emulatorStatus(), frame_sha256: `f${emu.frame}` },
    emu_reload_latest: () => {
      emu.rev = head();
      emu.frame = 0;
      return emulatorStatus();
    },
    emu_pause: (p) => {
      emu.paused = p.paused === true;
      return emulatorStatus();
    },
    emu_set_speed: (p) => {
      emu.speed = Number(p.multiplier);
      return emulatorStatus();
    },
    emu_step_frames: () => {
      emu.frame += 1;
      return emulatorStatus();
    },
    emu_input: emulatorStatus,
    emu_save_state: () => ({ artifact_sha256: `sha-${emu.rev}`, core_version: "fake" }),
    emu_load_state: emulatorStatus,
  };

  const invokeCommand: StudioClient["invokeCommand"] = async (name, params) => {
    if (name !== "emu_capture_frame") calls.push([name, params]);
    const handler = handlers[name] ?? fail("UNKNOWN_COMMAND", `unknown command: ${name}`);
    return handler(params);
  };

  const wait = () =>
    delayMs > 0 ? new Promise((resolve) => setTimeout(resolve, delayMs)) : Promise.resolve();

  const say = async (turnId: string, text: string) => {
    // One chunk per message without a delay: a re-render per word would dominate the tests.
    for (const delta of delayMs > 0 ? (text.match(/\S+\s*/g) ?? []) : [text]) {
      if (cancelled) throw { code: "TURN_CANCELLED", message: "agent turn cancelled" };
      emit("agent.message", { turn_id: turnId, delta, done: false });
      await wait();
    }
  };

  const useTool = async (turnId: string, tool: string, params: Record<string, unknown>) => {
    const call = { turn_id: turnId, call_id: `call-${seq}`, tool };
    emit("agent.tool_call", { ...call, status: "started" });
    await wait();
    const result = await invokeCommand(tool, { project_id: FAKE_PROJECT_ID, ...params });
    emit("agent.tool_call", { ...call, status: "completed", result });
  };

  const agent: AgentAccess = {
    configure: async (input) => {
      agentStatus = {
        configured: true,
        provider: input.provider,
        model: input.model,
        base_url: input.base_url ?? null,
        has_key: Boolean(input.api_key),
        cli: null,
        effort: null,
      };
      return agentStatus;
    },
    status: async () => agentStatus,
    testConnection: async (input) => ({ ok: true, provider: input.provider, model: input.model }),
    findLocalModels: async () => [],
    listModels: async () => ({
      partial: false,
      models: ["Orchard", "Lantern", "Tidepool"].map((name) => ({
        id: `made-up-${name.toLowerCase()}`,
        name: `Made Up ${name}`,
        isDefault: false,
        efforts: [],
        defaultEffort: null,
      })),
    }),
    cancelTurn: async () => {
      cancelled = true;
      return true;
    },
    newChat: async () => {
      cancelled = true;
      emit("agent.chat_cleared", {});
    },
    sendMessage: async ({ prompt }) => {
      cancelled = false;
      prompts.push(prompt);
      turn += 1;
      const turnId = `turn-${turn}`;
      emit("agent.prompt", { turn_id: turnId, text: prompt });
      try {
        await say(turnId, "I'll check how the enemies line up first.");
        await useTool(turnId, "entity_search", { schema_id: "enemies", query: "" });
        await useTool(turnId, "entity_get_batch", {
          schema_id: "enemies",
          entity_ids: ["0", "1", "2"],
        });
        await say(
          turnId,
          [
            "## What I found",
            "",
            "The **Clay Knight** jumps past its neighbours:",
            "",
            "| Enemy | Level | Hit points |",
            "| --- | ---: | ---: |",
            "| Moss Guard | 8 | 40 |",
            "| Lantern Bat | 11 | 65 |",
            "| Clay Knight | 14 | 90 |",
            "",
            "1. Lower its level so the *second room* feels fair.",
            "2. Leave `hp` alone until you have played it.",
            "",
          ].join("\n"),
        );
        await useTool(turnId, "entity_propose", {
          schema_id: "enemies",
          entity_id: "2",
          expected_revision: head(),
          fields: { level: { kind: "u8", value: 12 } },
        });
        const content = "Approve it, then seat the cartridge to try it.";
        emit("agent.message", { turn_id: turnId, content, done: true });
        const usage = { limits: [], tokens: { used: 48_000, window: 200_000 } };
        return { turn_id: turnId, content, tool_calls: 3, usage };
      } catch (err) {
        emit("agent.error", { turn_id: turnId, ...(err as object) });
        throw err;
      }
    },
  };

  const client: StudioClient = {
    mode,
    listCommands: async () => [],
    invokeCommand,
    pictures: async ({ ids }) => pictureReply(ids.map(() => 1)),
    subscribeStudioEvents: (onEvent, _onError, onSubscribed) => {
      listeners.add(onEvent);
      onSubscribed?.();
      return () => {
        listeners.delete(onEvent);
      };
    },
    agent,
  };

  return { client, calls, prompts, emit, runningRev: () => emu.rev, headRev: head };
}
