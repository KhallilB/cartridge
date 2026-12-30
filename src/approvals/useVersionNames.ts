import { useEffect, useRef, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { parseVersionNames } from "../ipc/contracts";
import type { VersionName } from "../ipc/types";
import { bundleWords } from "./model";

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
  // The project a request is out for. A save during it waits, so its answer is never thrown away.
  const asking = useRef<string | null>(null);
  const lastPage = useRef("");

  // biome-ignore lint/correctness/useExhaustiveDependencies: `held` is new after every answer, even an empty one.
  useEffect(() => {
    if (!isShown) {
      lastPage.current = "";
      return;
    }
    const { newest, count } = missingFrom(names, headRev);
    const page = `${projectId} ${newest} ${count}`;
    // An answer that named nothing isn't asked for again.
    if (asking.current === projectId || count === 0 || lastPage.current === page) return;
    asking.current = projectId;
    lastPage.current = page;
    client
      .invokeCommand("revision_list", {
        project_id: projectId,
        before_rev: newest + 1,
        limit: count,
      })
      .then(parseVersionNames)
      .then((read) => (read.ok ? read.value : []))
      .catch(() => [])
      .then((versions) => {
        if (asking.current !== projectId) return;
        asking.current = null;
        setHeld((prev) => {
          const known = prev.projectId === projectId ? prev.names : NO_VERSION_NAMES;
          const added = versions.map((version) => {
            const name = bundleWords(version.name) ?? version.name;
            return [version.rev, { ...version, name }] as const;
          });
          return { projectId, names: new Map([...known, ...added]) };
        });
      });
  }, [client, projectId, headRev, isShown, held]);

  return names;
}
