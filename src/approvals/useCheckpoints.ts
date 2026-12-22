import { useEffect, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { parseCheckpointListResponse, parseErrorPayload } from "../ipc/contracts";
import type { CheckpointRecord, StudioEvent } from "../ipc/types";

const PAGE = 50;
const NONE: readonly CheckpointRecord[] = [];

export interface Checkpoints {
  readonly items: readonly CheckpointRecord[];
  readonly total: number;
  readonly error: string | null;
}

/** Newest saved checkpoints, read again whenever one is pinned. */
export function useCheckpoints(
  client: StudioClient,
  projectId: string,
  activity: readonly StudioEvent[],
): Checkpoints {
  const [state, setState] = useState<Checkpoints>({ items: NONE, total: 0, error: null });
  const lastPin = activity.filter((e) => e.kind === "checkpoint.pinned").at(-1)?.seq ?? 0;

  // biome-ignore lint/correctness/useExhaustiveDependencies: a new pin makes the list stale.
  useEffect(() => {
    let active = true;
    client
      .invokeCommand("checkpoint_list", { project_id: projectId, offset: 0, limit: PAGE })
      .then((raw) => {
        if (!active) return;
        const parsed = parseCheckpointListResponse(raw);
        setState(
          parsed.ok
            ? { items: parsed.value.items, total: parsed.value.total, error: null }
            : { items: NONE, total: 0, error: parsed.error },
        );
      })
      .catch((err) => {
        if (active) setState((prev) => ({ ...prev, error: parseErrorPayload(err).message }));
      });
    return () => {
      active = false;
    };
  }, [client, projectId, lastPin]);

  return state;
}
