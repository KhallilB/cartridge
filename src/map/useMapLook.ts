import { useEffect, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import { type MapLook, type MapSize, parseMapLook } from "./look";
import { type DecodedMapImage, readMapArt } from "./mapModel";

export type MapRead<T> =
  | { readonly status: "loading" }
  | { readonly status: "error"; readonly message: string }
  | { readonly status: "ready"; readonly value: T };

/** A map's art, and who and what is on it, both from version `rev`. */
export interface MapView {
  readonly rev: number;
  readonly art: MapRead<DecodedMapImage>;
  readonly look: MapRead<MapLook>;
}

const LOADING = { status: "loading" } as const;

const settle = <T>(read: Promise<T>): Promise<MapRead<T>> =>
  read.then(
    (value) => ({ status: "ready", value }),
    (err) => ({ status: "error", message: parseErrorPayload(err).message }),
  );

export async function readLook(
  client: StudioClient,
  projectId: string,
  mapId: string,
  rev: number,
  part?: MapSize,
) {
  const params = { project_id: projectId, map_id: mapId, rev, ...part };
  const parsed = parseMapLook(await client.invokeCommand("map_look", params), part);
  if (!parsed.ok) throw new Error(parsed.error);
  const { project_id, rev: readRev, look } = parsed.value;
  if (project_id !== projectId || readRev !== rev || look.map.id !== mapId)
    throw new Error("The answer was for a different map");
  return look;
}

interface MapReads {
  readonly art: Promise<DecodedMapImage>;
  readonly look: Promise<MapLook>;
}
/** Enough for the open map and the pictures round it. An art can be large. */
const MAPS_KEPT = 8;
const maps = new WeakMap<StudioClient, Map<string, MapReads>>();
/** A version's maps never change, so each is read once. One that fails is read again. */
export function readMapOnce(
  client: StudioClient,
  projectId: string,
  mapId: string,
  rev: number,
): MapReads {
  const kept = maps.get(client) ?? new Map<string, MapReads>();
  maps.set(client, kept);
  const key = JSON.stringify([projectId, mapId, rev]);
  const reads = kept.get(key) ?? {
    art: readMapArt(client, projectId, mapId, rev),
    look: readLook(client, projectId, mapId, rev),
  };
  const isNew = !kept.has(key);
  // The one that wasn't used for longest is the first to go.
  kept.delete(key);
  kept.set(key, reads);
  for (const oldest of kept.keys()) if (kept.size > MAPS_KEPT) kept.delete(oldest);
  if (isNew)
    Promise.all([reads.art, reads.look]).catch(() => {
      if (kept.get(key) === reads) kept.delete(key);
    });
  return reads;
}

/** Shows a map's art before its marks, but keeps old marks until a newer version has both. */
export function useMapView(
  client: StudioClient,
  projectId: string,
  mapId: string | null,
  rev: number,
): MapView {
  const [held, setHeld] = useState<MapView & { readonly mapId: string }>();
  useEffect(() => {
    if (mapId === null) return setHeld(undefined);
    const load = new AbortController();
    const { art, look } = readMapOnce(client, projectId, mapId, rev);
    const reading = settle(art);
    void reading.then((art) => {
      const now = { mapId, rev, art, look: LOADING };
      const whole = (old: MapView) => old.art.status === "ready" && old.look.status === "ready";
      if (!load.signal.aborted) setHeld((old) => (old?.mapId === mapId && whole(old) ? old : now));
    });
    void settle(look).then(async (look) => {
      const art = await reading;
      if (!load.signal.aborted) setHeld({ mapId, rev, art, look });
    });
    return () => load.abort();
  }, [client, mapId, projectId, rev]);
  // An older version's error says nothing about this one, so it isn't kept.
  const keeps = held?.mapId === mapId && (held.rev === rev || held.art.status !== "error");
  return keeps ? held : { rev, art: LOADING, look: LOADING };
}
