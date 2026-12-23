import { useEffect, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { type EntitySchema, parseEntitySearchResponse, parseErrorPayload } from "../ipc/contracts";

export interface EntityHit {
  readonly schemaId: string;
  readonly schemaLabel: string;
  readonly entityId: string;
  readonly label: string;
}

export type EntitySearchState =
  | { readonly status: "searching" }
  | { readonly status: "ready"; readonly hits: readonly EntityHit[] }
  | { readonly status: "error"; readonly message: string };

const SEARCHING: EntitySearchState = { status: "searching" };
const NOTHING: EntitySearchState = { status: "ready", hits: [] };

export interface EntitySearchRequest {
  readonly client: StudioClient;
  /** Null pauses the search, such as while its popup is closed. */
  readonly projectId: string | null;
  readonly schemas: readonly EntitySchema[];
  readonly query: string;
  readonly limit?: number;
  readonly debounceMs?: number;
}

/** Searches every schema in order and drops an answer that a newer query has replaced. */
export function useEntitySearch({
  client,
  projectId,
  schemas,
  query,
  limit = 20,
  debounceMs = 60,
}: EntitySearchRequest): EntitySearchState {
  const [state, setState] = useState<EntitySearchState>(SEARCHING);
  const idle = projectId === null || schemas.length === 0;

  useEffect(() => {
    if (idle) return;
    let active = true;
    setState(SEARCHING);
    const search = async () => {
      const hits: EntityHit[] = [];
      for (const schema of schemas) {
        const raw = await client.invokeCommand("entity_search", {
          project_id: projectId,
          schema_id: schema.id,
          query,
          limit,
        });
        if (!active) return;
        const parsed = parseEntitySearchResponse(raw);
        if (!parsed.ok) throw { code: "INVALID_RESPONSE", message: parsed.error };
        for (const { id, label } of parsed.value.items) {
          hits.push({ schemaId: schema.id, schemaLabel: schema.label, entityId: id, label });
        }
      }
      if (active) setState({ status: "ready", hits });
    };
    const timer = setTimeout(() => {
      search().catch((err) => {
        if (active) setState({ status: "error", message: parseErrorPayload(err).message });
      });
    }, debounceMs);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [client, debounceMs, idle, limit, projectId, query, schemas]);

  return idle ? NOTHING : state;
}
