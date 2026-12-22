import { type AgentFocus, parseAgentFocusPayload } from "../approvals/model";
import type { StudioClient, Unsubscribe } from "../ipc/client";
import {
  type EntitySchema,
  type ErrorPayload,
  type ProjectSnapshot,
  type ProposalSummary,
  type StudioEvent,
  parseEntitySchemasResponse,
  parseErrorPayload,
  parseProjectSnapshot,
  parseProposalList,
} from "../ipc/contracts";

export const DEFAULT_MAX_ACTIVITY = 200;

const STATE_CHANGING_EVENTS: ReadonlySet<string> = new Set([
  "revision.committed",
  "proposal.created",
  "proposal.rejected",
  "project.opened",
]);

export interface EntitySelection {
  readonly schemaId: string;
  readonly entityId: string;
  readonly label: string;
}

export type ConnectionState =
  | { readonly status: "idle" }
  | { readonly status: "loading"; readonly projectId: string }
  | {
      readonly status: "ready";
      readonly project: ProjectSnapshot;
      readonly profileId: string | null;
      readonly schemas: readonly EntitySchema[];
      readonly proposals: readonly ProposalSummary[];
      readonly resyncing: boolean;
    }
  | { readonly status: "error"; readonly projectId: string; readonly error: ErrorPayload };

export interface StudioState {
  readonly mode: "tauri" | "preview";
  readonly connection: ConnectionState;
  readonly lastSeq: number;
  readonly activity: readonly StudioEvent[];
  readonly selection: EntitySelection | null;
  readonly followAgent: boolean;
  readonly agentFocus: AgentFocus | null;
  readonly emuInputOwner: "human" | "agent" | null;
  readonly emuAgentKeys: number;
  readonly streamError: ErrorPayload | null;
}

export interface StudioStore {
  getSnapshot(): StudioState;
  subscribe(listener: () => void): Unsubscribe;
  connect(projectId: string): Promise<void>;
  reconnect(): Promise<void>;
  /** Reloads the project but keeps the event stream, which loses events while it reattaches. */
  refresh(): Promise<void>;
  disconnect(): void;
  selectEntity(selection: EntitySelection | null): void;
  setFollowAgent(enabled: boolean): void;
}

export interface StudioStoreOptions {
  readonly maxActivity?: number;
  readonly canFollow?: () => boolean;
}

interface HydratedData {
  readonly project: ProjectSnapshot;
  readonly profileId: string | null;
  readonly schemas: readonly EntitySchema[];
  readonly proposals: readonly ProposalSummary[];
}

/** Joins a streamed reply's text into one entry, so a long reply cannot push out older activity. */
function appendActivity(
  activity: readonly StudioEvent[],
  event: StudioEvent,
  max: number,
): readonly StudioEvent[] {
  const last = activity.at(-1);
  const [prev, next] = [last && streamedDelta(last), streamedDelta(event)];
  if (last && prev && next && prev.turn_id === next.turn_id) {
    const payload = { ...next, delta: prev.delta + next.delta };
    return [...activity.slice(0, -1), { ...last, payload }];
  }
  return [...activity.slice(Math.max(0, activity.length - max + 1)), event];
}

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null;
}

function streamedDelta({ kind, payload }: StudioEvent) {
  if (kind !== "agent.message" || typeof payload !== "object" || payload === null) return null;
  if (!("turn_id" in payload && "delta" in payload && "done" in payload)) return null;
  const { turn_id, delta, done } = payload;
  return typeof turn_id === "string" && typeof delta === "string" && done === false
    ? { turn_id, delta, done }
    : null;
}

export function createStudioStore(
  client: StudioClient,
  options: StudioStoreOptions = {},
): StudioStore {
  const maxActivity = Math.max(1, options.maxActivity ?? DEFAULT_MAX_ACTIVITY);
  const listeners = new Set<() => void>();

  let state: StudioState = {
    mode: client.mode,
    connection: { status: "idle" },
    lastSeq: 0,
    activity: [],
    selection: null,
    followAgent: false,
    agentFocus: null,
    emuInputOwner: null,
    emuAgentKeys: 0,
    streamError: null,
  };

  let activeProjectId: string | null = null;
  let unsubEvents: Unsubscribe | null = null;
  let epoch = 0;
  let resyncInFlight: Promise<void> | null = null;
  let resyncQueued = false;

  const emit = () => {
    for (const listener of listeners) {
      listener();
    }
  };

  const setState = (next: StudioState) => {
    state = next;
    emit();
  };

  const detachEvents = () => {
    if (unsubEvents) {
      const fn = unsubEvents;
      unsubEvents = null;
      fn();
    }
  };

  const fetchSnapshot = async (projectId: string): Promise<HydratedData> => {
    const rawProject = await client.invokeCommand("project_get", { project_id: projectId });
    const parsedProject = parseProjectSnapshot(rawProject);
    if (!parsedProject.ok) {
      throw { code: "INVALID_RESPONSE", message: parsedProject.error } satisfies ErrorPayload;
    }

    let profileId: string | null = null;
    let schemas: readonly EntitySchema[] = [];
    try {
      const rawSchemas = await client.invokeCommand("entity_schemas", { project_id: projectId });
      const parsedSchemas = parseEntitySchemasResponse(rawSchemas);
      if (!parsedSchemas.ok) {
        throw { code: "INVALID_RESPONSE", message: parsedSchemas.error } satisfies ErrorPayload;
      }
      profileId = parsedSchemas.value.profile_id;
      schemas = parsedSchemas.value.schemas;
    } catch (err) {
      const normalized = parseErrorPayload(err);
      if (normalized.code !== "CAPABILITY_DENIED") {
        throw normalized;
      }
    }

    const rawProposals = await client.invokeCommand("proposal_list", { project_id: projectId });
    const parsedProposals = parseProposalList(rawProposals);
    if (!parsedProposals.ok) {
      throw { code: "INVALID_RESPONSE", message: parsedProposals.error } satisfies ErrorPayload;
    }

    return {
      project: parsedProject.value,
      profileId,
      schemas,
      proposals: parsedProposals.value,
    };
  };

  const scheduleResync = (): Promise<void> => {
    if (!activeProjectId) return Promise.resolve();
    if (resyncInFlight) {
      resyncQueued = true;
      // The read in flight may predate the caller's commit, so wait for the queued one too.
      return resyncInFlight.then(() => resyncInFlight ?? undefined);
    }

    const projectId = activeProjectId;
    const expectedEpoch = epoch;

    if (state.connection.status === "ready" && !state.connection.resyncing) {
      setState({
        ...state,
        connection: { ...state.connection, resyncing: true },
      });
    }

    resyncInFlight = (async () => {
      try {
        const data = await fetchSnapshot(projectId);
        if (epoch !== expectedEpoch) return;
        setState({
          ...state,
          connection: {
            status: "ready",
            project: data.project,
            profileId: data.profileId,
            schemas: data.schemas,
            proposals: data.proposals,
            resyncing: false,
          },
        });
      } catch (err) {
        if (epoch !== expectedEpoch) return;
        const normalized = parseErrorPayload(err);
        if (state.connection.status === "ready") {
          setState({
            ...state,
            streamError: normalized,
            connection: { ...state.connection, resyncing: false },
          });
        } else {
          setState({
            ...state,
            connection: { status: "error", projectId, error: normalized },
          });
        }
      } finally {
        if (epoch === expectedEpoch) {
          resyncInFlight = null;
          if (resyncQueued && activeProjectId === projectId) {
            resyncQueued = false;
            void scheduleResync();
          }
        }
      }
    })();

    return resyncInFlight;
  };

  const attachEvents = (expectedEpoch: number) => {
    detachEvents();
    let syncAttach = true;
    unsubEvents = client.subscribeStudioEvents(
      (event) => {
        if (epoch !== expectedEpoch || activeProjectId !== event.project_id) return;
        if (event.seq <= state.lastSeq) return;

        const hasGap = state.lastSeq > 0 && event.seq > state.lastSeq + 1;
        // Button presses arrive too fast to log; they would push the chat out of history.
        const nextActivity =
          event.kind === "emu.input"
            ? state.activity
            : appendActivity(state.activity, event, maxActivity);

        let nextAgentFocus = state.agentFocus;
        let nextSelection = state.selection;
        let nextEmuOwner = state.emuInputOwner;
        let nextEmuAgentKeys = state.emuAgentKeys;
        if (event.kind === "agent.focus") {
          const parsedFocus = parseAgentFocusPayload(event.payload, event.seq, event.timestamp_ms);
          if (parsedFocus.ok) {
            nextAgentFocus = parsedFocus.value;
            if (state.followAgent && (options.canFollow?.() ?? true)) {
              nextSelection = {
                schemaId: parsedFocus.value.schemaId,
                entityId: parsedFocus.value.entityId,
                label: parsedFocus.value.summary || parsedFocus.value.entityId,
              };
            }
          }
        } else if (event.kind === "emu.input" && isRecord(event.payload)) {
          if (event.payload.source === "agent" && typeof event.payload.keys === "number") {
            nextEmuAgentKeys = event.payload.keys;
          }
        } else if (event.kind === "emu.takeover" && isRecord(event.payload)) {
          if (event.payload.owner === "human" || event.payload.owner === "agent") {
            nextEmuOwner = event.payload.owner;
            nextEmuAgentKeys = 0;
          }
        }

        setState({
          ...state,
          lastSeq: event.seq,
          activity: nextActivity,
          agentFocus: nextAgentFocus,
          selection: nextSelection,
          emuInputOwner: nextEmuOwner,
          emuAgentKeys: nextEmuAgentKeys,
          streamError: null,
        });

        if (hasGap || STATE_CHANGING_EVENTS.has(event.kind)) {
          void scheduleResync();
        }
      },
      (error) => {
        if (epoch !== expectedEpoch) return;
        setState({ ...state, streamError: error });
        void scheduleResync();
      },
      () => {
        if (epoch !== expectedEpoch || syncAttach) return;
        void scheduleResync();
      },
    );
    syncAttach = false;
  };

  return {
    getSnapshot: () => state,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    async connect(projectId) {
      epoch += 1;
      const currentEpoch = epoch;
      resyncQueued = false;
      resyncInFlight = null;
      activeProjectId = projectId;

      setState({
        mode: client.mode,
        connection: { status: "loading", projectId },
        lastSeq: 0,
        activity: [],
        selection: null,
        followAgent: state.followAgent,
        agentFocus: null,
        emuInputOwner: null,
        emuAgentKeys: 0,
        streamError: null,
      });

      attachEvents(currentEpoch);
      await scheduleResync();
    },
    async reconnect() {
      if (!activeProjectId) return;
      setState({ ...state, streamError: null });
      attachEvents(epoch);
      await scheduleResync();
    },
    refresh: scheduleResync,
    disconnect() {
      epoch += 1;
      resyncQueued = false;
      resyncInFlight = null;
      activeProjectId = null;
      detachEvents();
      setState({
        mode: client.mode,
        connection: { status: "idle" },
        lastSeq: 0,
        activity: [],
        selection: null,
        followAgent: false,
        agentFocus: null,
        emuInputOwner: null,
        emuAgentKeys: 0,
        streamError: null,
      });
    },
    selectEntity(selection) {
      setState({ ...state, selection });
    },
    setFollowAgent(enabled) {
      const nextSelection =
        enabled && state.agentFocus
          ? {
              schemaId: state.agentFocus.schemaId,
              entityId: state.agentFocus.entityId,
              label: state.agentFocus.summary || state.agentFocus.entityId,
            }
          : state.selection;
      setState({ ...state, followAgent: enabled, selection: nextSelection });
    },
  };
}
