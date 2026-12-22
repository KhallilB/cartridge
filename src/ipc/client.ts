import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen as tauriListen } from "@tauri-apps/api/event";
import {
  type AgentConfigureInput,
  type AgentSendInput,
  type AgentStatus,
  type AgentTestResult,
  type AgentTurnReply,
  type CliAgentCheck,
  type CommandMeta,
  type EntitySchemasResponse,
  type EntitySearchResponse,
  type ErrorPayload,
  type LocalModelOption,
  type McpClientStatus,
  type McpConnection,
  type ProjectSnapshot,
  type ProposalSummary,
  STUDIO_EVENT_CHANNEL,
  type StudioEvent,
  parseAgentStatus,
  parseAgentTestResult,
  parseAgentTurnReply,
  parseCliAgentCheckList,
  parseCommandMetaList,
  parseErrorPayload,
  parseLocalModelList,
  parseMcpClientStatus,
  parseMcpClientStatusList,
  parseMcpConnection,
  parseStudioEvent,
} from "./contracts";

export type Unsubscribe = () => void;

/** Desktop only. The token is its own call so reading the endpoint never exposes it. */
export interface McpAccess {
  connection(): Promise<McpConnection>;
  sessionToken(): Promise<string>;
  cancelInFlight?(): Promise<void>;
  detectClients?(): Promise<readonly McpClientStatus[]>;
  registerClient?(clientId: string): Promise<McpClientStatus>;
  checkCliAgents?(): Promise<readonly CliAgentCheck[]>;
}

/** Desktop only. Credentials stay in the OS keychain and Rust memory. */
export interface AgentAccess {
  configure(input: AgentConfigureInput): Promise<AgentStatus>;
  status(): Promise<AgentStatus>;
  /** Checks these settings without saving them. */
  testConnection(input: AgentConfigureInput): Promise<AgentTestResult>;
  sendMessage(input: AgentSendInput): Promise<AgentTurnReply>;
  cancelTurn(): Promise<boolean>;
  /** Forgets this project's chat and stops its running turn. */
  newChat(projectId: string): Promise<void>;
  /** Probes loopback Ollama / LM Studio servers for installed models. */
  discoverLocal?(): Promise<readonly LocalModelOption[]>;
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
    mcp: {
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
      async detectClients() {
        try {
          const parsed = parseMcpClientStatusList(await transport.invoke("mcp_detect_clients"));
          if (!parsed.ok) {
            throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
          }
          return parsed.value;
        } catch (err) {
          throw parseErrorPayload(err);
        }
      },
      async registerClient(clientId) {
        try {
          const parsed = parseMcpClientStatus(
            await transport.invoke("mcp_register_client", { clientId }),
          );
          if (!parsed.ok) {
            throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
          }
          return parsed.value;
        } catch (err) {
          throw parseErrorPayload(err);
        }
      },
      async checkCliAgents() {
        try {
          const parsed = parseCliAgentCheckList(await transport.invoke("mcp_check_cli_agents"));
          if (!parsed.ok) {
            throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
          }
          return parsed.value;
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
      async discoverLocal() {
        try {
          const parsed = parseLocalModelList(await transport.invoke("agent_discover_local"));
          if (!parsed.ok) {
            throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
          }
          return parsed.value;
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
          name: "offset",
          label: "Offset",
          field_type: { kind: "u32" },
          constraints: { min: 0, max: 255, readonly: false },
        },
      ],
    },
  ],
};

const PREVIEW_ITEMS = [
  { id: "hdr-entry", label: "Header Entry Point" },
  { id: "hdr-title", label: "ROM Title Block" },
  { id: "hdr-checksum", label: "Header Complement Check" },
] as const;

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

export function createPreviewStudioClient(): StudioClient {
  const listeners = new Set<(event: StudioEvent) => void>();
  let rev = 0;
  let seq = 0;
  const records: Record<string, Record<string, unknown>> = {
    "hdr-entry": { offset: { kind: "u32", value: 0 } },
    "hdr-title": { offset: { kind: "u32", value: 160 } },
    "hdr-checksum": { offset: { kind: "u32", value: 189 } },
  };
  const staged = new Map<string, { entityId: string; fields: Record<string, unknown> }>();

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
          return [] satisfies readonly ProposalSummary[];
        case "entity_get":
          return {
            project_id: PREVIEW_PROJECT_ID,
            rev,
            record: { schema_id: "rom_sections", id: entityId, fields: { ...records[entityId] } },
          };
        case "entity_propose": {
          const id = `preview-prop-${++seq}`;
          const f = params.fields;
          const fields =
            typeof f === "object" && f !== null && !Array.isArray(f)
              ? { ...Object.fromEntries(Object.entries(f)) }
              : {};
          staged.set(id, { entityId, fields });
          return { id };
        }
        case "changes_commit": {
          const prop =
            typeof params.proposal_id === "string" ? staged.get(params.proposal_id) : null;
          if (prop) {
            records[prop.entityId] = { ...records[prop.entityId], ...prop.fields };
            rev += 1;
          }
          return { rev };
        }
        case "entity_search": {
          const schemaId = typeof params.schema_id === "string" ? params.schema_id : "rom_sections";
          const query = typeof params.query === "string" ? params.query.trim().toLowerCase() : "";
          const filtered = PREVIEW_ITEMS.filter(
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
