import { type AgentFocus, parseAgentFocusPayload } from "../approvals/model";
import { isTurnEdge } from "../emulator/controller/agentWork";
import { parseEmuInputEvent } from "../emulator/model";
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
import { type AgentPane, parseAgentPane } from "../shell/agentPane";

export const DEFAULT_MAX_ACTIVITY = 200;

const STATE_CHANGING_EVENTS: ReadonlySet<string> = new Set([
  "revision.committed",
  "proposal.created",
  "proposal.rejected",
  "project.opened",
  "project.renamed",
]);

export interface EntitySelection {
  readonly schemaId: string;
  readonly entityId: string;
  /** Null when an agent picked it. Its name then comes from the record. */
  readonly label: string | null;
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

/** When each of these was last seen, as `seq`. A long turn pushes its own start out of `activity`. */
interface Turn {
  readonly prompt: number;
  readonly cleared: number;
  readonly ended: number;
}

const NO_TURN: Turn = { prompt: 0, cleared: 0, ended: 0 };

function nextTurn(turn: Turn, event: StudioEvent): Turn {
  if (!isTurnEdge(event)) return turn;
  if (event.kind === "agent.prompt") return { ...turn, prompt: event.seq };
  if (event.kind === "agent.chat_cleared") return { ...turn, cleared: event.seq };
  return { ...turn, ended: event.seq };
}

/** Whether the agent still works on your last message. */
export const isAnswering = ({ prompt, cleared, ended }: Turn) => prompt > Math.max(cleared, ended);

export interface StudioState {
  readonly mode: "tauri" | "preview";
  readonly connection: ConnectionState;
  readonly lastSeq: number;
  readonly activity: readonly StudioEvent[];
  readonly selection: EntitySelection | null;
  readonly followAgent: boolean;
  readonly agentFocus: AgentFocus | null;
  /** The last pane the agent pointed to while being followed. */
  readonly agentPane: AgentPane | null;
  /** The last pane it asked for since your last message, opened or not. Pointing comes after it. */
  readonly agentWants: AgentPane | null;
  readonly turn: Turn;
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
  /** Opens what the agent points to. A record that is already open keeps the name it has. */
  selectForAgent(record: Pick<EntitySelection, "schemaId" | "entityId">): void;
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
  const payload = last && foldedPayload(last, event);
  if (last && payload) return [...activity.slice(0, -1), { ...last, payload }];
  return [...activity.slice(Math.max(0, activity.length - max + 1)), event];
}

/** One payload for two events the chat shows as one, so a run of them can't fill the window. */
function foldedPayload(last: StudioEvent, event: StudioEvent) {
  const [prev, next] = [streamedDelta(last), streamedDelta(event)];
  if (prev && next && prev.turn_id === next.turn_id) {
    return { ...next, delta: prev.delta + next.delta };
  }
  const call = refusedCall(event);
  return call && call === refusedCall(last) ? event.payload : null;
}

/** The id one message's refused calls share; an agent can make any number of them. */
function refusedCall({ kind, payload }: StudioEvent) {
  if (kind !== "agent.tool_call" || typeof payload !== "object" || payload === null) return null;
  const id = "call_id" in payload ? payload.call_id : null;
  return typeof id === "string" && id.endsWith("-call-refused") ? id : null;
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
    agentPane: null,
    agentWants: null,
    turn: NO_TURN,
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

  /** A record that is already open keeps the name it has. */
  const agentSelection = ({
    schemaId,
    entityId,
  }: Pick<EntitySelection, "schemaId" | "entityId">): EntitySelection => {
    const { selection } = state;
    const isOpen = selection?.schemaId === schemaId && selection.entityId === entityId;
    return isOpen ? selection : { schemaId, entityId, label: null };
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
        let nextAgentPane = state.agentPane;
        const turn = nextTurn(state.turn, event);
        let nextWants = state.agentWants;
        let nextSelection = state.selection;
        let nextEmuAgentKeys = state.emuAgentKeys;
        if (event.kind === "agent.focus") {
          const parsedFocus = parseAgentFocusPayload(event.payload, event.seq, event.timestamp_ms);
          if (parsedFocus.ok) [nextAgentFocus, nextWants] = [parsedFocus.value, null];
        } else if (event.kind === "ui.navigate") {
          const parsedPane = parseAgentPane(event.payload, event.seq);
          if (parsedPane.ok) nextWants = parsedPane.value;
          const follows = state.followAgent && (options.canFollow?.() ?? true);
          if (follows && parsedPane.ok) {
            nextAgentPane = parsedPane.value;
            const { record } = parsedPane.value;
            if (record) nextSelection = agentSelection(record);
          }
        } else if (event.kind === "agent.prompt" || event.kind === "agent.chat_cleared") {
          nextWants = null;
        } else if (event.kind === "emu.input") {
          const press = parseEmuInputEvent(event.payload);
          if (press.ok && press.value.source === "agent") nextEmuAgentKeys = press.value.keys;
        } else if (event.kind === "emu.takeover") {
          nextEmuAgentKeys = 0;
        }

        setState({
          ...state,
          lastSeq: event.seq,
          activity: nextActivity,
          agentFocus: nextAgentFocus,
          agentPane: nextAgentPane,
          agentWants: nextWants,
          turn,
          selection: nextSelection,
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
        agentPane: null,
        agentWants: null,
        turn: NO_TURN,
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
        agentPane: null,
        agentWants: null,
        turn: NO_TURN,
        emuAgentKeys: 0,
        streamError: null,
      });
    },
    selectEntity(selection) {
      setState({ ...state, selection });
    },
    selectForAgent(record) {
      setState({ ...state, selection: agentSelection(record) });
    },
    setFollowAgent(enabled) {
      setState({ ...state, followAgent: enabled, agentPane: null });
    },
  };
}
