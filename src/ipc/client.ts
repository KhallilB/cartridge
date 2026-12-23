import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen as tauriListen } from "@tauri-apps/api/event";
import {
  type AgentConfigureInput,
  type AgentSendInput,
  type AgentStatus,
  type AgentTestResult,
  type AgentTurnReply,
  type CommandMeta,
  type ConnectableAgentId,
  type EntitySchemasResponse,
  type EntitySearchResponse,
  type ErrorPayload,
  type FieldDisplay,
  type LocalModel,
  type McpConnection,
  type OutsideAgent,
  type ProjectSnapshot,
  type ProposalSummary,
  STUDIO_EVENT_CHANNEL,
  type StudioEvent,
  parseAgentStatus,
  parseAgentTestResult,
  parseAgentTurnReply,
  parseCommandMetaList,
  parseErrorPayload,
  parseLocalModels,
  parseMcpConnection,
  parseOutsideAgent,
  parseOutsideAgents,
  parseStudioEvent,
} from "./contracts";
import {
  CARAVAN,
  CARAVAN_SCHEMA,
  type MadeUpRecord,
  PATROL,
  PATROL_CHANGES,
  PATROL_NAMES,
  PATROL_SCHEMA,
  patrolError,
  patrolNotes,
  patrolView,
  previewMadeUp,
} from "./madeUpPatrols";
import { drawMadeUpPictures } from "./madeUpPictures";

export type Unsubscribe = () => void;

/** Desktop only. The token is its own call so reading the endpoint never exposes it. */
export interface McpAccess {
  connection(): Promise<McpConnection>;
  sessionToken(): Promise<string>;
  /** Which outside agents are installed here, and whether they already point at this app. */
  outsideAgents(): Promise<readonly OutsideAgent[]>;
  /** Adds Cartridge to that agent's own settings file. */
  connectAgent(agent: ConnectableAgentId): Promise<OutsideAgent>;
  cancelInFlight?(): Promise<void>;
}

/** Desktop only. Credentials stay in the OS keychain and Rust memory. */
export interface AgentAccess {
  configure(input: AgentConfigureInput): Promise<AgentStatus>;
  status(): Promise<AgentStatus>;
  /** Checks these settings without saving them. */
  testConnection(input: AgentConfigureInput): Promise<AgentTestResult>;
  /** Models served by Ollama or LM Studio on this computer. */
  findLocalModels(): Promise<readonly LocalModel[]>;
  sendMessage(input: AgentSendInput): Promise<AgentTurnReply>;
  cancelTurn(): Promise<boolean>;
  /** Forgets this project's chat and stops its running turn. */
  newChat(projectId: string): Promise<void>;
}

export interface StudioClient {
  readonly mode: "tauri" | "preview";
  listCommands(): Promise<readonly CommandMeta[]>;
  invokeCommand(name: string, params: Record<string, unknown>): Promise<unknown>;
  subscribeStudioEvents(
    onEvent: (event: StudioEvent) => void,
    onTransportError?: (error: ErrorPayload) => void,
    onSubscribed?: () => void,
  ): Unsubscribe;
  /** One reply for all of them: see `parsePictures`. */
  pictures?(input: {
    readonly projectId: string;
    readonly rev: number;
    readonly set: string;
    readonly ids: readonly number[];
  }): Promise<ArrayBuffer>;
  readonly mcp?: McpAccess;
  readonly agent?: AgentAccess;
  emitPreviewEvent?: (event: StudioEvent) => void;
}

export interface TauriTransport {
  invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
  listen: (event: string, handler: (ev: { payload: unknown }) => void) => Promise<() => void>;
}

const defaultTauriTransport: TauriTransport = {
  invoke: (cmd, args) => tauriInvoke<unknown>(cmd, args),
  listen: (event, handler) => tauriListen<unknown>(event, handler),
};

export function createTauriStudioClient(
  transport: TauriTransport = defaultTauriTransport,
): StudioClient {
  return {
    mode: "tauri",
    async listCommands() {
      try {
        const raw = await transport.invoke("command_list");
        const parsed = parseCommandMetaList(raw);
        if (!parsed.ok) {
          throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
        }
        return parsed.value;
      } catch (err) {
        throw parseErrorPayload(err);
      }
    },
    async invokeCommand(name, params) {
      try {
        return await transport.invoke("command_invoke", { name, params });
      } catch (err) {
        throw parseErrorPayload(err);
      }
    },
    async pictures(input) {
      try {
        const reply = await transport.invoke("rom_pictures", input);
        if (reply instanceof ArrayBuffer) return reply;
        const message = "The pictures aren't binary";
        throw { code: "INVALID_RESPONSE", message } satisfies ErrorPayload;
      } catch (err) {
        throw parseErrorPayload(err);
      }
    },
    mcp: {
      async connectAgent(agent) {
        try {
          const parsed = parseOutsideAgent(await transport.invoke("mcp_connect_agent", { agent }));
          if (!parsed.ok) {
            throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
          }
          return parsed.value;
        } catch (err) {
          throw parseErrorPayload(err);
        }
      },
      async outsideAgents() {
        try {
          const parsed = parseOutsideAgents(await transport.invoke("mcp_outside_agents"));
          if (!parsed.ok) {
            throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
          }
          return parsed.value;
        } catch (err) {
          throw parseErrorPayload(err);
        }
      },
      async connection() {
        try {
          const parsed = parseMcpConnection(await transport.invoke("mcp_connection"));
          if (!parsed.ok) {
            throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
          }
          return parsed.value;
        } catch (err) {
          throw parseErrorPayload(err);
        }
      },
      async sessionToken() {
        try {
          return String(await transport.invoke("mcp_session_token"));
        } catch (err) {
          throw parseErrorPayload(err);
        }
      },
      async cancelInFlight() {
        try {
          await transport.invoke("mcp_cancel");
        } catch (err) {
          throw parseErrorPayload(err);
        }
      },
    },
    agent: {
      async configure(input) {
        try {
          const parsed = parseAgentStatus(await transport.invoke("agent_configure", { input }));
          if (!parsed.ok) {
            throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
          }
          return parsed.value;
        } catch (err) {
          throw parseErrorPayload(err);
        }
      },
      async status() {
        try {
          const parsed = parseAgentStatus(await transport.invoke("agent_status"));
          if (!parsed.ok) {
            throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
          }
          return parsed.value;
        } catch (err) {
          throw parseErrorPayload(err);
        }
      },
      async testConnection(input) {
        try {
          const parsed = parseAgentTestResult(
            await transport.invoke("agent_test_connection", { input }),
          );
          if (!parsed.ok) {
            throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
          }
          return parsed.value;
        } catch (err) {
          throw parseErrorPayload(err);
        }
      },
      async findLocalModels() {
        try {
          const parsed = parseLocalModels(await transport.invoke("agent_find_local_models"));
          if (!parsed.ok) {
            throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
          }
          return parsed.value;
        } catch (err) {
          throw parseErrorPayload(err);
        }
      },
      async sendMessage(input) {
        try {
          const parsed = parseAgentTurnReply(
            await transport.invoke("agent_send_message", { input }),
          );
          if (!parsed.ok) {
            throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
          }
          return parsed.value;
        } catch (err) {
          throw parseErrorPayload(err);
        }
      },
      async cancelTurn() {
        try {
          return Boolean(await transport.invoke("agent_cancel_turn"));
        } catch (err) {
          throw parseErrorPayload(err);
        }
      },
      async newChat(projectId) {
        try {
          await transport.invoke("agent_new_chat", { projectId });
        } catch (err) {
          throw parseErrorPayload(err);
        }
      },
    },
    subscribeStudioEvents(onEvent, onTransportError, onSubscribed) {
      let active = true;
      let unlisten: (() => void) | null = null;

      void transport
        .listen(STUDIO_EVENT_CHANNEL, (ev) => {
          if (!active) return;
          const parsed = parseStudioEvent(ev.payload);
          if (parsed.ok) {
            onEvent(parsed.value);
          } else {
            onTransportError?.({ code: "INVALID_EVENT", message: parsed.error });
          }
        })
        .then((fn) => {
          if (!active) {
            fn();
          } else {
            unlisten = fn;
            onSubscribed?.();
          }
        })
        .catch((err) => {
          if (active) onTransportError?.(parseErrorPayload(err));
        });

      return () => {
        active = false;
        if (unlisten) {
          const fn = unlisten;
          unlisten = null;
          fn();
        }
      };
    },
  };
}

export const PREVIEW_PROJECT_ID = "preview-homebrew";

const PREVIEW_SNAPSHOT: ProjectSnapshot = {
  project: {
    id: PREVIEW_PROJECT_ID,
    title: "CARTRIDGE_HB (Preview)",
    base_blob_sha256: "0000000000000000000000000000000000000000000000000000000000000000",
    head_rev: 0,
    created_at: 0,
  },
  header: {
    platform_id: "gba",
    title: "CARTRIDGE_HB",
    game_code: "CHB0",
    maker_code: "00",
    version: 0,
    header_checksum_valid: true,
    rom_size: 256,
    sha256: "0000000000000000000000000000000000000000000000000000000000000000",
  },
  head_blob_sha256: "0000000000000000000000000000000000000000000000000000000000000000",
  capabilities: [
    { kind: "hex_inspect", available: false, reason: "the browser preview has no ROM" },
    { kind: "byte_diff", available: false, reason: "the browser preview has no ROM" },
    { kind: "entity_read", available: true, reason: null },
    { kind: "entity_edit", available: true, reason: null },
    { kind: "map_view", available: false, reason: "no map adapter in preview" },
    { kind: "patch_export", available: false, reason: "preview mode is read-only" },
    { kind: "playtest", available: false, reason: "Tauri backend inactive" },
  ],
};

const shownAs = (display: Partial<FieldDisplay>): FieldDisplay => ({
  short_label: null,
  group: null,
  member: null,
  names: null,
  picture: null,
  technical: false,
  ...display,
});

/** Made-up lists: one short, with a repeated name, and one long enough to search. */
const PREVIEW_NAMES: Readonly<Record<string, readonly string[]>> = {
  ...PATROL_NAMES,
  kinds: ["Code (0)", "Text", "Code (2)"],
  banks: Array.from({ length: 24 }, (_, i) => `Bank ${String.fromCharCode(65 + i)}`),
};

const PREVIEW_SCHEMAS: EntitySchemasResponse = {
  project_id: PREVIEW_PROJECT_ID,
  rev: 0,
  profile_id: "clean-room-preview",
  schemas: [
    {
      id: "rom_sections",
      label: "ROM Sections",
      fields: [
        {
          name: "kind",
          label: "Section kind",
          field_type: { kind: "u8" },
          constraints: { min: 0, max: 255, readonly: false },
          display: shownAs({ short_label: "Kind", group: "What it holds", names: "kinds" }),
        },
        {
          name: "bank",
          label: "Memory bank",
          field_type: { kind: "u8" },
          constraints: { min: 0, max: 23, readonly: false },
          display: shownAs({ short_label: "Bank", group: "Where it is", names: "banks" }),
        },
        {
          name: "offset",
          label: "Offset",
          field_type: { kind: "u32" },
          constraints: { min: 0, max: 255, readonly: false },
          display: shownAs({ group: "Where it is" }),
        },
        {
          name: "copies",
          label: "Copies",
          field_type: { kind: "u8" },
          constraints: { min: 1, max: 4, readonly: false },
          display: shownAs({ group: "Copies" }),
        },
        {
          name: "address",
          label: "Stored address",
          field_type: { kind: "pointer" },
          constraints: { min: null, max: null, readonly: true },
          display: shownAs({ technical: true }),
        },
      ],
    },
    PATROL_SCHEMA,
    CARAVAN_SCHEMA,
  ],
};

const PREVIEW_ITEMS: Readonly<Record<string, readonly { id: string; label: string }[]>> = {
  patrols: [{ id: PATROL.id, label: "Tollgate Patrol" }],
  caravans: [{ id: CARAVAN.id, label: "Salt Road Caravan" }],
  rom_sections: [
    { id: "hdr-entry", label: "Header Entry Point" },
    { id: "hdr-title", label: "ROM Title Block" },
    { id: "hdr-checksum", label: "Header Complement Check" },
  ],
};

const isPatrol = (schemaId: unknown) =>
  schemaId === PATROL.schema_id || schemaId === CARAVAN.schema_id;

const sectionView = (record: MadeUpRecord) => ({
  record,
  names: {},
  limits: { copies: { min: 1, max: 1, reason: "1 of 1, can't add more yet" } },
  outcome: null,
});

const PREVIEW_COMMANDS: readonly CommandMeta[] = [
  {
    name: "project_get",
    description: "Fetch project snapshot",
    risk: "read_only",
    required_capabilities: [],
    input_schema: { type: "object" },
  },
  {
    name: "entity_schemas",
    description: "List entity schemas",
    risk: "read_only",
    required_capabilities: [],
    input_schema: { type: "object" },
  },
  {
    name: "entity_search",
    description: "Search entities by schema",
    risk: "read_only",
    required_capabilities: [],
    input_schema: { type: "object" },
  },
  {
    name: "proposal_list",
    description: "List project proposals",
    risk: "read_only",
    required_capabilities: [],
    input_schema: { type: "object" },
  },
];

const previewSection = (kind: number, offset: number): Record<string, unknown> => ({
  kind: { kind: "u8", value: kind },
  bank: { kind: "u8", value: 1 },
  offset: { kind: "u32", value: offset },
  copies: { kind: "u8", value: 1 },
  address: { kind: "pointer", value: 0x08000000 + offset },
});

const PREVIEW_BYTES: readonly number[] = Array.from({ length: 256 }, (_, i) => (i * 31) & 0xff);
/** Two of the first six bytes stay as they are. */
const PREVIEW_PATCHES = [
  { offset: 0x40, bytes: [0x0c, 0xdf, 0x07, 0x1d, 0x00, 0x64] },
  { offset: 0xa0, bytes: [0x63, 0x03] },
];

export function createPreviewStudioClient(): StudioClient {
  const listeners = new Set<(event: StudioEvent) => void>();
  let rev = 0;
  let lastProposal = 0;
  let lastEvent = 0;
  /** The records of each version, oldest first. */
  const versions: Record<string, Readonly<Record<string, unknown>>>[] = [
    {
      "hdr-entry": previewSection(0, 0),
      "hdr-title": previewSection(1, 160),
      "hdr-checksum": previewSection(9, 189),
      [PATROL.id]: PATROL.fields,
      [CARAVAN.id]: CARAVAN.fields,
    },
  ];
  /** The bytes of each version, oldest first. */
  const games = [PREVIEW_BYTES];
  const findAt = (version: unknown) => {
    const records = versions[Number(version ?? rev)] ?? versions[rev];
    return (schema_id: string, id: string): MadeUpRecord => {
      const fields = records?.[id];
      if (fields) return { schema_id, id, fields };
      throw { code: "NOT_FOUND", message: `There is no record ${id}` } satisfies ErrorPayload;
    };
  };
  const proposals = new Map<unknown, ProposalSummary>();
  const suggest = (id: string, change: Readonly<Record<string, unknown>>) =>
    proposals.set(id, {
      id,
      project_id: PREVIEW_PROJECT_ID,
      request_id: id,
      expected_revision: rev,
      patch_json: JSON.stringify({ kind: "byte_patches", ...change }),
      status: "pending",
      reject_reason: null,
      expires_at: 0,
      created_at: 0,
    });
  const propose = (id: string, record: Pick<MadeUpRecord, "schema_id" | "id">, fields: unknown) =>
    suggest(id, { schema_id: record.schema_id, entity_id: record.id, fields, patches: [] });
  propose("preview-suggestion", PATROL, PATROL_CHANGES);
  suggest("preview-bytes", { patches: PREVIEW_PATCHES });
  /** Tells the chat about it as well, which only lists the waiting ones by itself. */
  const close = (id: unknown, closed: Partial<ProposalSummary>) => {
    const proposal = proposals.get(id);
    if (!proposal) return;
    proposals.set(id, { ...proposal, ...closed });
    const event = {
      seq: ++lastEvent,
      project_id: PREVIEW_PROJECT_ID,
      kind: "proposal.created",
      payload: { proposal_id: proposal.id },
      timestamp_ms: 0,
    } as const;
    for (const listener of listeners) listener(event);
  };

  return {
    mode: "preview",
    async listCommands() {
      return PREVIEW_COMMANDS;
    },
    async invokeCommand(name, params) {
      const entityId = typeof params.entity_id === "string" ? params.entity_id : "hdr-entry";
      switch (name) {
        case "project_get":
          return { ...PREVIEW_SNAPSHOT, project: { ...PREVIEW_SNAPSHOT.project, head_rev: rev } };
        case "entity_schemas":
          return { ...PREVIEW_SCHEMAS, rev };
        case "proposal_list":
          return [...proposals.values()] satisfies readonly ProposalSummary[];
        case "entity_get":
          return {
            project_id: PREVIEW_PROJECT_ID,
            rev,
            ...(isPatrol(params.schema_id) ? patrolView : sectionView)(
              findAt(params.rev)(String(params.schema_id), entityId),
            ),
          };
        case "change_preview":
          return {
            project_id: PREVIEW_PROJECT_ID,
            rev: params.rev ?? rev,
            records: previewMadeUp(params.edits, findAt(params.rev), (schemaId) =>
              isPatrol(schemaId)
                ? {
                    schema: schemaId === CARAVAN.schema_id ? CARAVAN_SCHEMA : PATROL_SCHEMA,
                    view: patrolView,
                    error: patrolError,
                    notes: patrolNotes,
                  }
                : { schema: PREVIEW_SCHEMAS.schemas[0], view: sectionView },
            ),
          };
        case "entity_names": {
          const names = PREVIEW_NAMES[String(params.list)] ?? [];
          return {
            project_id: PREVIEW_PROJECT_ID,
            rev: params.rev ?? rev,
            list: params.list,
            names: names.map((name, value) => ({ value, name })),
          };
        }
        case "rom_read_region": {
          const [version, offset] = [Number(params.rev ?? rev), Number(params.offset)];
          const bytes = games[version]?.slice(offset, offset + Number(params.len)) ?? [];
          return { project_id: PREVIEW_PROJECT_ID, rev: version, offset, len: bytes.length, bytes };
        }
        case "entity_propose": {
          const id = `preview-prop-${++lastProposal}`;
          propose(id, { schema_id: String(params.schema_id), id: entityId }, params.fields);
          return { id };
        }
        case "changes_commit": {
          const proposal = proposals.get(params.proposal_id);
          if (proposal) {
            const { entity_id: id, fields, patches } = JSON.parse(proposal.patch_json);
            const records = versions[rev] ?? {};
            versions.push(id ? { ...records, [id]: { ...records[id], ...fields } } : records);
            const game = [...(games[rev] ?? [])];
            for (const { offset, bytes } of patches) game.splice(offset, bytes.length, ...bytes);
            games.push(game);
            rev += 1;
          }
          close(params.proposal_id, { status: "committed" });
          return { rev };
        }
        case "changes_reject":
          close(params.proposal_id, {
            status: "rejected",
            reject_reason: String(params.reason),
          });
          return { id: params.proposal_id, status: "rejected" };
        case "entity_search": {
          const schemaId = typeof params.schema_id === "string" ? params.schema_id : "rom_sections";
          const query = typeof params.query === "string" ? params.query.trim().toLowerCase() : "";
          const filtered = (PREVIEW_ITEMS[schemaId] ?? []).filter(
            (item) =>
              query.length === 0 ||
              item.label.toLowerCase().includes(query) ||
              item.id.toLowerCase().includes(query),
          );
          const response: EntitySearchResponse = {
            project_id: PREVIEW_PROJECT_ID,
            rev: 0,
            schema_id: schemaId,
            items: filtered,
            total: filtered.length,
            offset: 0,
            limit: 50,
            truncated: false,
            next_offset: null,
          };
          return response;
        }
        default:
          throw {
            code: "UNKNOWN_COMMAND",
            message: `unknown command: ${name}`,
          } satisfies ErrorPayload;
      }
    },
    pictures: async ({ set, ids }) => drawMadeUpPictures(set, ids),
    subscribeStudioEvents(onEvent, _onTransportError, onSubscribed) {
      listeners.add(onEvent);
      onSubscribed?.();
      return () => {
        listeners.delete(onEvent);
      };
    },
    emitPreviewEvent(event) {
      for (const listener of listeners) {
        listener(event);
      }
    },
  };
}
