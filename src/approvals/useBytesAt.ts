import { useEffect, useState } from "react";
import { parseRomRegion } from "../hex/hexModel";
import type { StudioClient } from "../ipc/client";
import type { BytePlace } from "./bytePlaces";

/** Each place's bytes, in order. Undefined until they have been read, and null when they can't be. */
export type BytesAt = readonly (readonly number[])[] | null | undefined;

/** The most the runtime reads at once. */
const MAX_READ = 4096;

/** Every read loads the whole game, so places near each other share one. */
function readsFor(places: readonly BytePlace[]): readonly BytePlace[] {
  const reads: BytePlace[] = [];
  for (const place of places) {
    const last = reads.at(-1);
    const length = last ? place.offset + place.length - last.offset : 0;
    if (last && length <= MAX_READ) reads[reads.length - 1] = { offset: last.offset, length };
    else reads.push(place);
  }
  return reads;
}

async function readBytes(
  client: StudioClient,
  projectId: string,
  rev: number,
  places: readonly BytePlace[],
) {
  const regions = await Promise.all(
    readsFor(places).map(async ({ offset, length }) => {
      const params = { project_id: projectId, rev, offset, len: length };
      const parsed = parseRomRegion(await client.invokeCommand("rom_read_region", params));
      if (!parsed.ok) throw new Error(parsed.error);
      const { value } = parsed;
      if (value.rev !== rev || value.offset !== offset || value.bytes.length !== length)
        throw new Error("The reply was for different bytes");
      return value;
    }),
  );
  return places.map(({ offset, length }) => {
    const from = regions.find((r) => offset >= r.offset && offset < r.offset + r.bytes.length);
    const start = offset - (from?.offset ?? 0);
    return from?.bytes.slice(start, start + length) ?? [];
  });
}

/** Bytes as they are in one version. `places` go lowest first and don't overlap. */
export function useBytesAt(
  client: StudioClient | undefined,
  projectId: string,
  rev: number,
  places: readonly BytePlace[],
): BytesAt {
  const wanted = JSON.stringify([projectId, rev, places]);
  const [held, setHeld] = useState<{ wanted: string; bytes: BytesAt } | null>(null);
  useEffect(() => {
    // Read back from the text, so equal places in a new array aren't read again.
    const [project, version, asked] = JSON.parse(wanted) as [string, number, BytePlace[]];
    if (!client || asked.length === 0) return;
    let active = true;
    const settle = (bytes: BytesAt) => active && setHeld({ wanted, bytes });
    readBytes(client, project, version, asked).then(settle, () => settle(null));
    return () => {
      active = false;
    };
  }, [client, wanted]);

  if (!client) return null;
  return held?.wanted === wanted ? held.bytes : undefined;
}
