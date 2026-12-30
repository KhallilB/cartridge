import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen as tauriListen } from "@tauri-apps/api/event";
import {
  type AgentConfigureInput,
  type AgentSendInput,
  type AgentStatus,
  type AgentTestResult,
  type AgentTurnReply,
  type CliAgent,
  type CliKind,
  type CommandMeta,
  type ConnectableAgentId,
  type Effort,
  type EntitySchemasResponse,
  type EntitySearchResponse,
  type ErrorPayload,
  type LocalModel,
  type McpConnection,
  type ModelList,
  type OutsideAgent,
  type ParseResult,
  type PlanUsage,
  type ProjectSnapshot,
  type ProposalSummary,
  STUDIO_EVENT_CHANNEL,
  type StudioEvent,
  parseAgentStatus,
  parseAgentTestResult,
  parseAgentTurnReply,
  parseCliAgent,
  parseCommandMetaList,
  parseErrorPayload,
  parseLocalModels,
  parseMcpConnection,
  parseModelList,
  parseOutsideAgent,
  parseOutsideAgents,
  parsePickedAgent,
  parsePlanUsage,
  parseStudioEvent,
} from "./contracts";
import { listMadeUp, reconcileMadeUp } from "./madeUpAuthoring";
import { type MadeUpGame, madeUpGame, recordChange } from "./madeUpGames";
import { type MadeUpRecord, previewMadeUp } from "./madeUpPatrols";
import { drawMadeUpPictures } from "./madeUpPictures";
import type { EntityResource } from "./types";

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
  /** The provider's models that can chat, whatever `input.model` says. Saves nothing. */
  listModels(input: AgentConfigureInput): Promise<ModelList>;
  sendMessage(input: AgentSendInput): Promise<AgentTurnReply>;
  cancelTurn(): Promise<boolean>;
  /** Forgets this project's chat and stops its running turn. */
  newChat(projectId: string): Promise<void>;
}

/** Desktop only. The chat's agent programs: Claude Code and Codex. */
export interface CliAgentAccess {
  /** Checks one agent. Sends nothing to a model. */
  check(kind: CliKind): Promise<CliAgent>;
  /** A null model or effort keeps the agent's own default. */
  choose(kind: CliKind, model: string | null, effort: Effort | null): Promise<AgentStatus>;
  /** First use's pick, saved only if nothing is. Gives what is saved either way. */
  chooseFirst(kind: CliKind): Promise<AgentStatus>;
  /** The desktop asks which file. Gives that agent's new state, or null if cancelled. */
  pickProgram(kind: CliKind): Promise<CliAgent | null>;
  /** How much of this agent's plan is used, read now. Never rejects. A newer read ends an older. */
  planUsage?(kind: CliKind): Promise<PlanUsage>;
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
  readonly cliAgents?: CliAgentAccess;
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

async function call<T>(
  transport: TauriTransport,
  command: string,
  args: Record<string, unknown>,
  parse: (raw: unknown) => ParseResult<T>,
): Promise<T> {
  try {
    const parsed = parse(await transport.invoke(command, args));
    if (parsed.ok) return parsed.value;
    throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
  } catch (err) {
    throw parseErrorPayload(err);
  }
}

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
      async listModels(input) {
        try {
          const parsed = parseModelList(await transport.invoke("agent_list_models", { input }));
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
    cliAgents: {
      check: (kind) => call(transport, "agent_cli_check", { kind }, parseCliAgent),
      choose: (kind, model, effort) =>
        call(transport, "agent_choose_cli", { kind, model, effort }, parseAgentStatus),
      chooseFirst: (kind) => call(transport, "agent_choose_first_cli", { kind }, parseAgentStatus),
      pickProgram: (kind) => call(transport, "agent_pick_program", { kind }, parsePickedAgent),
      planUsage: (kind) =>
        call(transport, "agent_plan_usage", { kind }, parsePlanUsage).catch(
          (): PlanUsage => ({ status: "not_available" }),
        ),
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
    { kind: "hex_inspect", available: false, reason: "the browser preview has no game file" },
    { kind: "byte_diff", available: false, reason: "the browser preview has no game file" },
    { kind: "entity_read", available: true, reason: null },
    { kind: "entity_edit", available: true, reason: null },
    { kind: "map_view", available: false, reason: "no map adapter in preview" },
    { kind: "patch_export", available: false, reason: "preview mode is read-only" },
    { kind: "playtest", available: false, reason: "this preview has no emulator" },
  ],
};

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

const PREVIEW_BYTES: readonly number[] = Array.from({ length: 256 }, (_, i) => (i * 31) & 0xff);
const UNKNOWN_GAME = "Cartridge doesn't know this game yet";
const snapshotOf = ({ known, isAuthored = false }: MadeUpGame): ProjectSnapshot => ({
  ...PREVIEW_SNAPSHOT,
  capabilities: [
    ...PREVIEW_SNAPSHOT.capabilities.map((cap) =>
      !known && (cap.kind === "entity_read" || cap.kind === "entity_edit")
        ? { ...cap, available: false, reason: UNKNOWN_GAME }
        : cap,
    ),
    ...(["entity_create", "entity_delete"] as const).map((kind) => ({
      kind,
      available: isAuthored,
      reason: isAuthored ? null : "this made-up game can only change what it has",
    })),
  ],
});

/** `game` picks which made-up game is open. */
export function createPreviewStudioClient(game: string | null = null): StudioClient {
  const opened = madeUpGame(game);
  const { known, schemas, names: nameLists, records, rulesFor, suggestions } = opened;
  const snapshot = snapshotOf(opened);
  const listAt = (version: unknown, schemaId: string) => {
    if (!opened.isAuthored) return opened.items[schemaId] ?? [];
    return listMadeUp(versions[Number(version ?? rev)] ?? {}, schemaId);
  };
  const nameOf = (schemaId: string, id: string) =>
    listAt(rev, schemaId).find((item) => item.id === id)?.label ?? null;
  const listeners = new Set<(event: StudioEvent) => void>();
  let rev = 0;
  let lastProposal = 0;
  let lastEvent = 0;
  /** The records of each version, oldest first. */
  const versions: Record<string, Readonly<Record<string, unknown>>>[] = [records];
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
  const namesIn = ({ schema_id, fields }: MadeUpRecord) => {
    const named = schemas.find(({ id }) => id === schema_id)?.fields ?? [];
    return Object.fromEntries(
      named.flatMap(({ name, display }) => {
        const { value } = (fields[name] ?? {}) as { value?: unknown };
        const shown = nameLists[display?.names ?? ""]?.[Number(value)];
        return shown ? [[name, shown]] : [];
      }),
    );
  };
  const proposals = new Map<unknown, ProposalSummary>();
  /** The records once such a suggestion is saved, by its id. */
  const reconciled = new Map<unknown, (typeof versions)[number]>();
  const suggest = (id: string, change: Readonly<Record<string, unknown>>, requestId = id) =>
    proposals.set(id, {
      id,
      project_id: PREVIEW_PROJECT_ID,
      request_id: requestId,
      expected_revision: rev,
      patch_json: JSON.stringify({ kind: "byte_patches", ...change }),
      status: "pending",
      reject_reason: null,
      expires_at: 0,
      created_at: 0,
    });
  for (const [id, change] of Object.entries(suggestions)) suggest(id, change);
  const close = (id: unknown, closed: Partial<ProposalSummary>) => {
    const proposal = proposals.get(id);
    if (proposal) proposals.set(id, { ...proposal, ...closed });
  };

  const tellCreated = (id: string) => {
    for (const listener of listeners)
      listener({
        seq: ++lastEvent,
        project_id: PREVIEW_PROJECT_ID,
        kind: "proposal.created",
        payload: { proposal_id: id },
        timestamp_ms: 0,
      });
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
          return { ...snapshot, project: { ...snapshot.project, head_rev: rev } };
        case "entity_schemas":
          if (!known)
            throw { code: "CAPABILITY_DENIED", message: UNKNOWN_GAME } satisfies ErrorPayload;
          return {
            project_id: PREVIEW_PROJECT_ID,
            rev,
            profile_id: "clean-room-preview",
            schemas,
          } satisfies EntitySchemasResponse;
        case "proposal_list":
          return [...proposals.values()] satisfies readonly ProposalSummary[];
        case "entity_get":
          return {
            project_id: PREVIEW_PROJECT_ID,
            rev,
            ...rulesFor(String(params.schema_id)).view(
              findAt(params.rev)(String(params.schema_id), entityId),
            ),
          };
        case "entity_get_batch": {
          const kind = String(params.schema_id);
          const ids = params.entity_ids as readonly string[];
          return {
            project_id: PREVIEW_PROJECT_ID,
            rev: params.rev ?? rev,
            records: ids.map((id) => findAt(params.rev)(kind, id)),
            names: ids.map((id) => namesIn(findAt(params.rev)(kind, id))),
            labels: ids.map((id) => nameOf(kind, id)),
          };
        }
        case "change_preview":
          return {
            project_id: PREVIEW_PROJECT_ID,
            rev: params.rev ?? rev,
            records: previewMadeUp(params.edits, findAt(params.rev), rulesFor, nameOf),
          };
        case "entity_names": {
          const names = nameLists[String(params.list)] ?? [];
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
          const fields = params.fields as MadeUpRecord["fields"];
          suggest(id, recordChange({ schema_id: String(params.schema_id), id: entityId, fields }));
          tellCreated(id);
          return { id };
        }
        case "authoring_reconcile": {
          const { mode, expected_revision: at } = params;
          if (mode === "propose" && at !== rev)
            throw {
              code: "REVISION_CONFLICT",
              message: `expected revision ${at}, but head is ${rev}`,
            } satisfies ErrorPayload;
          const [resource] = params.resources as readonly EntityResource[];
          const now = versions[Number(at)];
          if (!resource || !now)
            throw { code: "INVALID_PARAMS", message: "It is empty" } satisfies ErrorPayload;
          const { answer, after } = reconcileMadeUp(resource, schemas, now);
          const response = { project_id: PREVIEW_PROJECT_ID, rev: Number(at), mode, ...answer };
          if (mode === "dry_run") return response;
          const { diagnostics } = answer;
          if (!answer.ok)
            throw {
              code: "INVALID_PARAMS",
              message: diagnostics[0]?.message ?? "It failed",
              diagnostics,
            } satisfies ErrorPayload;
          const id = `prop-${params.request_id}`;
          if (!proposals.has(id)) {
            const what_changes = `Authoring bundle (1 resource(s): ${resource.ref})`;
            suggest(
              id,
              { patches: [{ offset: 0, bytes: [rev] }], what_changes },
              String(params.request_id),
            );
            reconciled.set(id, after);
            tellCreated(id);
          }
          return { ...response, proposal: proposals.get(id) };
        }
        case "changes_commit": {
          const proposal = proposals.get(params.proposal_id);
          if (proposal) {
            const { entity_id: id, fields, patches } = JSON.parse(proposal.patch_json);
            const records = versions[rev] ?? {};
            const edited = id ? { ...records, [id]: { ...records[id], ...fields } } : records;
            versions.push(reconciled.get(params.proposal_id) ?? edited);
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
          const schemaId =
            typeof params.schema_id === "string" ? params.schema_id : (schemas[0]?.id ?? "");
          const query = typeof params.query === "string" ? params.query.trim().toLowerCase() : "";
          const filtered = listAt(params.rev, schemaId).filter(
            (item) =>
              query.length === 0 ||
              item.label.toLowerCase().includes(query) ||
              item.id.toLowerCase().includes(query),
          );
          const offset = Number(params.offset ?? 0);
          const limit = Number(params.limit ?? 50);
          const end = offset + limit;
          const response: EntitySearchResponse = {
            project_id: PREVIEW_PROJECT_ID,
            rev: Number(params.rev ?? rev),
            schema_id: schemaId,
            items: filtered.slice(offset, end),
            total: filtered.length,
            offset,
            limit,
            truncated: end < filtered.length,
            next_offset: end < filtered.length ? end : null,
          };
          return response;
        }
        default:
          throw {
            code: "UNKNOWN_COMMAND",
            message: `The browser preview can't do this (${name})`,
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
