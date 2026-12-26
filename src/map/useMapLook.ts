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
    const reading = settle(readMapArt(client, projectId, mapId, rev));
    void reading.then((art) => {
      const now = { mapId, rev, art, look: LOADING };
      const whole = (old: MapView) => old.art.status === "ready" && old.look.status === "ready";
      if (!load.signal.aborted) setHeld((old) => (old?.mapId === mapId && whole(old) ? old : now));
    });
    void settle(readLook(client, projectId, mapId, rev)).then(async (look) => {
      const art = await reading;
      if (!load.signal.aborted) setHeld({ mapId, rev, art, look });
    });
    return () => load.abort();
  }, [client, mapId, projectId, rev]);
  // An older version's error says nothing about this one, so it isn't kept.
  const keeps = held?.mapId === mapId && (held.rev === rev || held.art.status !== "error");
  return keeps ? held : { rev, art: LOADING, look: LOADING };
}
