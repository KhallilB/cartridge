import { Button } from "@kb.ui/react";
import type { AgentFocus } from "../approvals/model";
import type { EntitySchema } from "../ipc/types";
import { TOOL_LABELS } from "../shell/ActivityRail";
import type { AgentPane } from "../shell/agentPane";
import { ActionTooltip } from "../ui/ActionTooltip";
import type { MapLook } from "./look";
import { isOn, markKey } from "./look";
import { type AgentLook, type MapStore, useMapState } from "./mapStore";

/** Names what the agent points to. Null while that isn't known, or when it is this whole map. */
function whereAgentIs(
  agent: AgentLook | null,
  mapId: string | null,
  look: MapLook | null,
  mapNames: ReadonlyMap<string, string>,
): string | null {
  if (!agent) return null;
  if (agent.mapId !== mapId) {
    const name = mapNames.get(agent.mapId);
    return name ? `${name}, another map` : null;
  }
  const { square, key } = agent;
  // An agent can name a square that isn't there.
  if (square && look && isOn(look, square)) return `a square, ${square.x} across, ${square.y} down`;
  return look?.marks.find((mark) => markKey(mark) === key)?.name ?? null;
}

/** Names what the agent showed off the map. Null when it wanted the map, or nothing. */
function whatElse(wants: AgentPane | null, points: AgentFocus | null, schemas: Schemas) {
  const record = wants ? wants.record : points;
  if (record) {
    const { schemaId, entityId } = record;
    const kind = schemas.find(({ id }) => id === schemaId)?.label ?? schemaId;
    return `${kind} ${entityId}, in ${TOOL_LABELS.entities}`;
  }
  return wants && wants.tool !== "map" ? TOOL_LABELS[wants.tool] : null;
}

type Schemas = readonly Pick<EntitySchema, "id" | "label">[];

export interface AgentStatusProps {
  readonly store: MapStore;
  /** The open map, once it is read, and what every map is called. */
  readonly look: MapLook | null;
  readonly mapNames: ReadonlyMap<string, string>;
  readonly schemas: Schemas;
  readonly isFollowed: boolean;
  /** The pane it asked for after what it points to. */
  readonly wants: AgentPane | null;
}

export interface AgentNoteProps extends AgentStatusProps {
  /** Goes to the place on a map, or else to what the note names instead. */
  readonly onBack: (isElsewhere: boolean) => void;
}

/** Read here, so that a new one draws only these lines again, and not the marks. */
function useAgent({ store, look, mapNames, schemas, isFollowed, wants }: AgentStatusProps) {
  const mapId = useMapState(store, (state) => state.mapId);
  const agentLook = useMapState(store, (state) => state.agentLook);
  const record = useMapState(store, (state) => state.agentRecord);
  // Without anything it showed there is no way back to it.
  const hasShown = agentLook !== null || record !== null || wants !== null;
  const isPaused = useMapState(store, (state) => state.agentPaused) && isFollowed && hasShown;
  const where = whereAgentIs(agentLook, mapId, look, mapNames);
  // A place it names comes first, or the button would lead away from who it points to.
  const elsewhere = isPaused && where === null ? whatElse(wants, record, schemas) : null;
  return { where, elsewhere, isPaused };
}

/** Says where the agent is while the map doesn't show it, and how to go there. */
export function AgentNote(props: AgentNoteProps) {
  const { store, isFollowed, onBack } = props;
  const { where, elsewhere, isPaused } = useAgent(props);
  const isOut = useMapState(
    store,
    ({ agentLook, agentAway, mapId }) => agentAway || (agentLook ?? { mapId }).mapId !== mapId,
  );
  const named = isOut && where ? where : elsewhere;
  const says = named ? `The agent points to ${named}` : isPaused && "Following is paused";
  if (!says) return null;
  return (
    <div className="crt-map-agent-note crt-arrive">
      {/* Read out by the status below the toolbar, once each time it changes. */}
      <span aria-hidden="true">{says}</span>
      {isFollowed && (
        <ActionTooltip label="Show what it points to, and follow it again">
          <Button
            size="sm"
            variant="secondary"
            aria-description="Shows what it points to, and follows it again"
            onClick={() => onBack(elsewhere !== null)}
          >
            Back to agent
          </Button>
        </ActionTooltip>
      )}
    </div>
  );
}

/** The same for screen readers, also when the map shows it. Moving the map doesn't repeat it. */
export function AgentStatus(props: AgentStatusProps) {
  const { where, elsewhere, isPaused } = useAgent(props);
  const named = where ?? elsewhere;
  return (
    <output className="crt-sr-only" aria-atomic="false">
      <span>{named && `The agent points to ${named}.`}</span>
      <span>{isPaused && "Following the agent is paused."}</span>
    </output>
  );
}
