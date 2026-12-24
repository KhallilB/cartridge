import { useEffect, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { parseEntitySearchResponse } from "../ipc/contracts";

/** The most rows one search may ask for; an exact id comes before others that contain it. */
const ROWS = 100;

/** What the record list calls this record, or null until that is known. */
export function useListedName(
  client: StudioClient,
  projectId: string,
  schemaId: string,
  entityId: string,
  rev: number,
): string | null {
  const key = JSON.stringify([projectId, schemaId, entityId]);
  const [held, setHeld] = useState<{ readonly key: string; readonly name: string } | null>(null);
  useEffect(() => {
    let active = true;
    const request = { project_id: projectId, schema_id: schemaId, query: entityId, rev };
    client.invokeCommand("entity_search", { ...request, limit: ROWS }).then(
      (raw) => {
        const parsed = parseEntitySearchResponse(raw);
        const found = parsed.ok && parsed.value.items.find(({ id }) => id === entityId);
        if (active && found) setHeld({ key, name: found.label });
      },
      // The heading then keeps the name it was opened with, or the record's own.
      () => {},
    );
    return () => {
      active = false;
    };
  }, [client, projectId, schemaId, entityId, rev, key]);
  return held?.key === key ? held.name : null;
}
