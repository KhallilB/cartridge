import type { AgentFocus } from "../approvals/model";
import { readRecord } from "../inspector/readRecords";
import type { StudioClient } from "../ipc/client";
import { type MapLook, markKey, refKey } from "./look";
import type { AgentLook } from "./mapStore";

/** Where a record is on a map, or null for Records. `open` is the map on screen, which needs no
 * read. A square is on the map the record is, or on the one it stands on. */
export async function placeOf(
  client: StudioClient,
  projectId: string,
  rev: number,
  { schemaId, entityId, square }: AgentFocus,
  open: MapLook | null = null,
): Promise<Omit<AgentLook, "seq"> | null> {
  const key = refKey({ schema_id: schemaId, id: entityId });
  const on = (mapId: string, key: string | null) => ({ mapId, key: square ? null : key, square });
  if (open?.marks.some((mark) => mark.record && markKey(mark) === key)) return on(open.map.id, key);
  try {
    if (schemaId === "maps") {
      // One square is enough to know that both are there, however large the map is.
      const { x, y } = square ?? { x: 0, y: 0 };
      const window = { x, y, width: 1, height: 1 };
      const asked = { project_id: projectId, map_id: entityId, rev, ...window };
      await client.invokeCommand("map_look", asked);
      return on(entityId, null);
    }
    const { outcome } = await readRecord(client, projectId, schemaId, entityId, rev);
    return outcome?.place ? on(outcome.place.map.id, key) : null;
  } catch {
    return null;
  }
}
