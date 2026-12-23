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
    throw { code: "INVALID_RESPONSE", message: "The answer was for a different list" };
  return names;
}

/** How long a record waits for its names before it opens with plain numbers. */
const GIVE_UP_MS = 5000;

type Lists = Map<string, ReturnType<typeof readList>>;

/** By client, project and version. */
const listsRead = new WeakMap<StudioClient, Map<string, Map<number, Lists>>>();
const VERSIONS_KEPT = 2;

function listsOf(client: StudioClient, projectId: string, rev: number): Lists {
  const projects = listsRead.get(client) ?? new Map<string, Map<number, Lists>>();
  listsRead.set(client, projects);
  const versions = projects.get(projectId) ?? new Map<number, Lists>();
  projects.set(projectId, versions);
  const lists: Lists = versions.get(rev) ?? new Map();
  versions.set(rev, lists);
  const newestFirst = [...versions.keys()].sort((a, b) => b - a);
  for (const old of newestFirst.slice(VERSIONS_KEPT)) versions.delete(old);
  return lists;
}

/** A version's names never change, so each list is read once. One that fails is read again. */
function sharedList(client: StudioClient, projectId: string, rev: number, list: string) {
  const lists = listsOf(client, projectId, rev);
  const known = lists.get(list);
  if (known) return known;
  const giveUp = new Promise<never>((_, fail) => setTimeout(fail, GIVE_UP_MS));
  const names = Promise.race([readList(client, projectId, rev, list), giveUp]);
  lists.set(list, names);
  names.catch(() => lists.delete(list));
  return names;
}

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
    const reads = wanted.split("\n").map(async (list) => {
      names.set(list, await sharedList(client, projectId, rev, list));
    });
    void Promise.allSettled(reads).then(() => {
      if (waiting) setHeld({ projectId, rev, wanted, names });
    });
    return () => {
      waiting = false;
    };
  }, [client, projectId, rev, wanted]);
  if (!client || !wanted) return NO_NAMES;
  const current = held.projectId === projectId && held.rev === rev && held.wanted === wanted;
  return current ? held.names : null;
}
