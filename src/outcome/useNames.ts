import { useEffect, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { type NameEntry, parseNameList } from "./model";

type Names = ReadonlyMap<string, readonly NameEntry[]>;
const NO_NAMES: Names = new Map();

async function readList(client: StudioClient, projectId: string, rev: number, list: string) {
  const params = { project_id: projectId, list, rev };
  const parsed = parseNameList(await client.invokeCommand("entity_names", params));
  if (!parsed.ok) throw { code: "INVALID_RESPONSE", message: parsed.error };
  const { project_id, rev: readRev, list: readList, names } = parsed.value;
  if (project_id !== projectId || readRev !== rev || readList !== list)
    throw { code: "INVALID_RESPONSE", message: "The reply was for a different list" };
  return [list, names] as const;
}

/**
 * Name lists by id for one version. A list that can't be read is left out, so its fields keep
 * their numbers. The last version's names stay until the new ones arrive, so controls don't swap.
 */
export function useNames(
  client: StudioClient | undefined,
  projectId: string,
  rev: number,
  lists: readonly string[],
): Names {
  const [held, setHeld] = useState({ projectId, names: NO_NAMES });
  const wanted = [...new Set(lists)].join("\n");
  useEffect(() => {
    if (!client || !wanted) return;
    let active = true;
    const reads = wanted.split("\n").map((list) => readList(client, projectId, rev, list));
    void Promise.allSettled(reads).then((results) => {
      const read = results.flatMap((r) => (r.status === "fulfilled" ? [r.value] : []));
      if (active) setHeld({ projectId, names: new Map(read) });
    });
    return () => {
      active = false;
    };
  }, [client, projectId, rev, wanted]);
  return held.projectId === projectId ? held.names : NO_NAMES;
}
