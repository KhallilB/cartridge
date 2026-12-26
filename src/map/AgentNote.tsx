import { Button } from "@kb.ui/react";
import { ActionTooltip } from "../ui/ActionTooltip";
import type { MapLook } from "./look";
import { markKey } from "./look";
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
  if (square) return `a square, ${square.x} across, ${square.y} down`;
  return look?.marks.find((mark) => markKey(mark) === key)?.name ?? null;
}

export interface AgentNoteProps {
  readonly store: MapStore;
  /** The open map, once it is read, and what every map is called. */
  readonly look: MapLook | null;
  readonly mapNames: ReadonlyMap<string, string>;
  readonly isFollowed: boolean;
  readonly onBack: () => void;
}

/** Read here, so that a new one draws only these lines again, and not the marks. */
function useWhere(store: MapStore, look: MapLook | null, mapNames: ReadonlyMap<string, string>) {
  const mapId = useMapState(store, (state) => state.mapId);
  return whereAgentIs(
    useMapState(store, (state) => state.agentLook),
    mapId,
    look,
    mapNames,
  );
}

/** Says where the agent is while the map doesn't show it, and how to go there. */
export function AgentNote({ store, look, mapNames, isFollowed, onBack }: AgentNoteProps) {
  const where = useWhere(store, look, mapNames);
  const isPaused = useMapState(store, (state) => state.agentPaused) && isFollowed;
  const isOut = useMapState(
    store,
    ({ agentLook, agentAway, mapId }) => agentAway || (agentLook ?? { mapId }).mapId !== mapId,
  );
  const says = isOut && where ? `The agent points to ${where}` : isPaused && "Following is paused";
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
            onClick={onBack}
          >
            Back to agent
          </Button>
        </ActionTooltip>
      )}
    </div>
  );
}

/** The same for screen readers, also when the map shows it. Moving the map doesn't repeat it. */
export function AgentStatus({ store, look, mapNames, isFollowed }: Omit<AgentNoteProps, "onBack">) {
  const where = useWhere(store, look, mapNames);
  const isPaused = useMapState(store, (state) => state.agentPaused) && isFollowed;
  return (
    <output className="crt-sr-only" aria-atomic="false">
      <span>{where && `The agent points to ${where}.`}</span>
      <span>{isPaused && "Following the agent is paused."}</span>
    </output>
  );
}
