import { parseAgentFocusPayload } from "../approvals/model";
import { isTurnEdge, recordsIn } from "../emulator/controller/agentWork";
import { isObj } from "../inspector/model";
import type { StudioEvent } from "../ipc/types";
import { type MapLook, isOn, markKey, refKey } from "./look";
import type { AgentLook } from "./mapStore";

type Spot = Pick<AgentLook, "key" | "square">;
/** Something the agent read or pointed to. `key` is its record's `refKey`. */
interface Read extends Spot {
  readonly key: string;
}

/** What one finished call read or pointed to, in its own order. */
export function readsIn(call: unknown): readonly Read[] {
  if (!isObj(call) || call.status !== "completed") return [];
  if (call.tool !== "agent_focus") return recordsIn(call).map((key) => ({ key, square: null }));
  const focus = parseAgentFocusPayload(isObj(call.result) ? call.result.payload : null, 0, 0);
  if (!focus.ok) return [];
  const { schemaId: schema_id, entityId: id, square } = focus.value;
  return [{ key: refKey({ schema_id, id }), square }];
}

/** The last of what the agent read in its turn that is on this map. Null once the turn is over. */
export function lastReadOn(look: MapLook, activity: readonly StudioEvent[]): Spot | null {
  const here = new Set(look.marks.flatMap((mark) => (mark.record ? [markKey(mark)] : [])));
  const map = refKey(look.map);
  for (let i = activity.length - 1; i >= 0; i--) {
    const event = activity[i];
    if (!event || isTurnEdge(event)) return null;
    if (event.kind !== "agent.tool_call") continue;
    const isHere = ({ key, square }: Read) =>
      square ? (here.has(key) || key === map) && isOn(look, square) : here.has(key);
    const last = readsIn(event.payload).filter(isHere).at(-1);
    if (last) return last;
  }
  return null;
}
