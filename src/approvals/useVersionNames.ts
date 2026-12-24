import { useEffect, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { parseVersionNames } from "../ipc/contracts";
import type { VersionName } from "../ipc/types";

/** The most versions the runtime names in one reply. */
const PAGE = 200;

export type VersionNames = ReadonlyMap<number, VersionName>;
export const NO_VERSION_NAMES: VersionNames = new Map();

/** The newest versions without a name yet: the last of them, and how many come in a row. */
function missingFrom(names: VersionNames, headRev: number) {
  let newest = headRev;
  while (newest >= 0 && names.has(newest)) newest -= 1;
  let count = 0;
  while (count < PAGE && count <= newest && !names.has(newest - count)) count += 1;
  return { newest, count };
}

/**
 * What each version is called, a page at a time from the newest. A saved version never changes, so
 * each is read once. One that can't be read has no name here, and shows only its number.
 */
export function useVersionNames(
  client: StudioClient,
  projectId: string,
  headRev: number,
  isShown: boolean,
): VersionNames {
  const [held, setHeld] = useState({ projectId, names: NO_VERSION_NAMES });
  const names = held.projectId === projectId ? held.names : NO_VERSION_NAMES;
  const { newest, count } = missingFrom(names, headRev);

  useEffect(() => {
    if (!isShown || count === 0) return;
    let active = true;
    const page = { project_id: projectId, before_rev: newest + 1, limit: count };
    client
      .invokeCommand("revision_list", page)
      .then((raw) => {
        const read = parseVersionNames(raw);
        if (!active || !read.ok) return;
        setHeld((prev) => {
          const known = prev.projectId === projectId ? prev.names : NO_VERSION_NAMES;
          const added = read.value.map((version) => [version.rev, version] as const);
          return { projectId, names: new Map([...known, ...added]) };
        });
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [client, projectId, newest, count, isShown]);

  return names;
}
