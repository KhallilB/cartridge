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

/** Says where the agent points while the map doesn't show it. */
export function AgentNote({ store, look, mapNames }: AgentNoteProps) {
  const where = useWhere(store, look, mapNames);
  const isOut = useMapState(
    store,
    ({ agentLook, agentAway, mapId }) => agentAway || (agentLook ?? { mapId }).mapId !== mapId,
  );
  if (!isOut || !where) return null;
  return (
    <div className="crt-map-agent-note crt-arrive">
      {/* Read out by the status below the toolbar, once each time it changes. */}
      <span aria-hidden="true">The agent points to {where}</span>
    </div>
  );
}

/** The same for screen readers, also when the map shows it. Moving the map doesn't repeat it. */
export function AgentStatus({ store, look, mapNames }: AgentNoteProps) {
  const where = useWhere(store, look, mapNames);
  return <output className="crt-sr-only">{where && `The agent points to ${where}.`}</output>;
}
