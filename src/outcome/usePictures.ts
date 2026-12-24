import { useEffect, useState } from "react";
import type { StudioClient } from "../ipc/client";
import type { ParseResult } from "../ipc/types";

/** Where a record's pictures are read from: the version it is shown at. */
export interface PictureSource {
  readonly client: StudioClient | undefined;
  readonly projectId: string;
  readonly rev: number;
}

/** A picture that can't be read is null. One that is still being read is missing. */
export type Pictures = ReadonlyMap<number, ImageData | null>;

const HEADER_BYTES = 4;
const UNREADABLE = { ok: false, error: "The pictures couldn't be read" } as const;

/** Each picture's width and height, then its dots, in the order of `ids`. 0 by 0 is left out. */
export function parsePictures(
  buffer: ArrayBuffer,
  ids: readonly number[],
): ParseResult<ReadonlyMap<number, ImageData>> {
  const view = new DataView(buffer);
  const found: { id: number; width: number; height: number; dots: number; end: number }[] = [];
  let at = 0;
  for (const id of ids) {
    const dots = at + HEADER_BYTES;
    if (dots > buffer.byteLength) return UNREADABLE;
    const [width, height] = [view.getUint16(at, true), view.getUint16(at + 2, true)];
    at = dots + width * height * 4;
    if (at > dots) found.push({ id, width, height, dots, end: at });
  }
  if (at !== buffer.byteLength) return UNREADABLE;
  const pictures = new Map<number, ImageData>();
  for (const { id, width, height, dots, end } of found) {
    // A copy, or one kept picture would hold on to the whole reply.
    const rgba = new Uint8ClampedArray(buffer.slice(dots, end));
    pictures.set(id, new ImageData(rgba, width, height));
  }
  return { ok: true, value: pictures };
}

type ReadPictures = NonNullable<StudioClient["pictures"]>;
interface Place {
  readonly projectId: string;
  readonly rev: number;
  readonly set: string;
}
interface Call {
  readonly ids: number[];
  readonly reply: Promise<Pictures>;
}
interface Shelf {
  /** Longest unused first. */
  readonly kept: Map<string, ImageData | null>;
  readonly reading: Map<string, Promise<ImageData | null>>;
  /** Calls about to be sent, by place. */
  readonly calls: Map<string, Call>;
}

const PICTURES_KEPT = 256;
/** The most the runtime sends at once. */
const MAX_IDS = 128;
const shelves = new WeakMap<StudioClient, Shelf>();

function shelfOf(client: StudioClient): Shelf {
  const shelf = shelves.get(client) ?? { kept: new Map(), reading: new Map(), calls: new Map() };
  shelves.set(client, shelf);
  return shelf;
}

const placeKey = ({ projectId, rev, set }: Place) => JSON.stringify([projectId, rev, set]);
const pictureKey = (place: Place, id: number) => `${placeKey(place)}${id}`;

function keep({ kept }: Shelf, key: string, picture: ImageData | null) {
  kept.delete(key);
  kept.set(key, picture);
  for (const oldest of kept.keys()) {
    if (kept.size <= PICTURES_KEPT) break;
    kept.delete(oldest);
  }
}

/** Every call reads the whole game, so all that are asked for together share one. */
function callFor(read: ReadPictures, { calls }: Shelf, place: Place): Call {
  const key = placeKey(place);
  const open = calls.get(key);
  if (open && open.ids.length < MAX_IDS) return open;
  const ids: number[] = [];
  const send = async () => {
    if (calls.get(key)?.ids === ids) calls.delete(key);
    const parsed = parsePictures(await read({ ...place, ids }), ids);
    if (!parsed.ok) throw { code: "INVALID_RESPONSE", message: parsed.error };
    return parsed.value;
  };
  const call = { ids, reply: Promise.resolve().then(send) };
  calls.set(key, call);
  return call;
}

/** A version's pictures never change, so each is read once. One whose call fails is read again. */
async function readPicture(client: StudioClient, read: ReadPictures, place: Place, id: number) {
  const shelf = shelfOf(client);
  const key = pictureKey(place, id);
  const known = shelf.kept.get(key);
  if (known !== undefined) {
    keep(shelf, key, known);
    return known;
  }
  const started = shelf.reading.get(key);
  if (started) return started;
  const call = callFor(read, shelf, place);
  call.ids.push(id);
  const reading = call.reply
    .then((pictures) => {
      const picture = pictures.get(id) ?? null;
      keep(shelf, key, picture);
      return picture;
    })
    .catch(() => null)
    .finally(() => shelf.reading.delete(key));
  shelf.reading.set(key, reading);
  return reading;
}

interface Held extends Place {
  readonly wanted: string;
  readonly pictures: Pictures;
}

/** Pictures of one set, read from one version of the game. */
export function usePictures(
  client: StudioClient | undefined,
  projectId: string,
  rev: number,
  set: string,
  ids: readonly number[],
): Pictures {
  const wanted = JSON.stringify([projectId, rev, set, ids]);
  const [held, setHeld] = useState<Held | null>(null);
  useEffect(() => {
    if (!client?.pictures) return;
    const read = client.pictures;
    // Read back from the text, so equal ids in a new array aren't read again.
    const [projectId, rev, set, ids] = JSON.parse(wanted) as [string, number, string, number[]];
    const place = { projectId, rev, set };
    let waiting = true;
    void Promise.all(
      ids.map(async (id) => [id, await readPicture(client, read, place, id)] as const),
    ).then((pictures) => {
      if (waiting) setHeld({ ...place, wanted, pictures: new Map(pictures) });
    });
    return () => {
      waiting = false;
    };
  }, [client, wanted]);

  if (held?.wanted === wanted) return held.pictures;
  if (!client?.pictures) return new Map(ids.map((id) => [id, null]));
  const { kept } = shelfOf(client);
  // Saving makes a new version of the same picture, which would otherwise blink.
  const last = held?.projectId === projectId && held.set === set ? held.pictures : null;
  return new Map(
    ids.flatMap((id) => {
      const picture = kept.get(pictureKey({ projectId, rev, set }, id)) ?? last?.get(id);
      return picture === undefined ? [] : [[id, picture] as const];
    }),
  );
}
