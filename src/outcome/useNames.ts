import { useEffect, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { type NameEntry, parseNameList } from "./model";

export type Names = ReadonlyMap<string, readonly NameEntry[]>;
const NO_NAMES: Names = new Map();

async function readList(client: StudioClient, projectId: string, rev: number, list: string) {
  const params = { project_id: projectId, list, rev };
  const parsed = parseNameList(await client.invokeCommand("entity_names", params));
  if (!parsed.ok) throw { code: "INVALID_RESPONSE", message: parsed.error };
  const { project_id, rev: readRev, list: readList, names } = parsed.value;
  if (project_id !== projectId || readRev !== rev || readList !== list)
    throw { code: "INVALID_RESPONSE", message: "The reply was for a different list" };
  return names;
}

/** How long a record waits for its names before it opens with plain numbers. */
const GIVE_UP_MS = 5000;

/**
 * Name lists by id for one version, or null until each has been read or has failed. A list that
 * fails or takes too long is left out for good, so its fields keep their numbers.
 */
export function useNames(
  client: StudioClient | undefined,
  projectId: string,
  rev: number,
  lists: readonly string[],
): Names | null {
  const wanted = [...new Set(lists)].join("\n");
  const [held, setHeld] = useState({ projectId, rev, wanted: "", names: NO_NAMES });
  useEffect(() => {
    if (!client || !wanted) return;
    const names = new Map<string, readonly NameEntry[]>();
    let waiting = true;
    const stop = () => {
      waiting = false;
      clearTimeout(timer);
    };
    const settle = () => {
      if (!waiting) return;
      stop();
      setHeld({ projectId, rev, wanted, names });
    };
    const timer = setTimeout(settle, GIVE_UP_MS);
    const reads = wanted.split("\n").map(async (list) => {
      const entries = await readList(client, projectId, rev, list);
      if (waiting) names.set(list, entries);
    });
    void Promise.allSettled(reads).then(settle);
    return stop;
  }, [client, projectId, rev, wanted]);
  if (!client || !wanted) return NO_NAMES;
  const current = held.projectId === projectId && held.rev === rev && held.wanted === wanted;
  return current ? held.names : null;
}
