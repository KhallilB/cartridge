import type { BytePatch } from "./model";

/** A run of bytes a suggestion writes. */
export interface BytePlace {
  readonly offset: number;
  readonly length: number;
}

/** A place with the bytes it will hold, cut short once enough are shown. */
export interface ShownPlace extends BytePlace {
  readonly after: readonly number[];
}

/** Where the patches land, lowest first. Ones that touch or overlap are one place. */
export function placesIn(patches: readonly BytePatch[]): readonly BytePlace[] {
  const places: { offset: number; length: number }[] = [];
  for (const { offset, bytes } of [...patches].sort((a, b) => a.offset - b.offset)) {
    const last = places.at(-1);
    if (last && offset <= last.offset + last.length)
      last.length = Math.max(last.length, offset + bytes.length - last.offset);
    else places.push({ offset, length: bytes.length });
  }
  return places;
}

export const isOutside = ({ offset, length }: BytePlace, romSize = Number.POSITIVE_INFINITY) =>
  offset + length > romSize;

export const bytesIn = (places: readonly BytePlace[]) =>
  places.reduce((sum, { length }) => sum + length, 0);

/** Reads what the patches write. Where they overlap the later one wins, as it does when saved. */
export function writtenBy(patches: readonly BytePatch[]) {
  const lastFirst = [...patches].reverse();
  const patchAt = (at: number) =>
    lastFirst.find(({ offset, bytes }) => at >= offset && at < offset + bytes.length);
  return ({ offset, length }: BytePlace): readonly number[] =>
    Array.from({ length }, (_, i) => offset + i).flatMap((at) => {
      const patch = patchAt(at);
      return patch?.bytes[at - patch.offset] ?? [];
    });
}

/** The first `limit` bytes. */
export function firstBytes(patches: readonly BytePatch[], limit: number): readonly ShownPlace[] {
  const written = writtenBy(patches);
  const shown: ShownPlace[] = [];
  let left = limit;
  for (const place of placesIn(patches)) {
    if (left === 0) break;
    const length = Math.min(left, place.length);
    shown.push({ ...place, after: written({ offset: place.offset, length }) });
    left -= length;
  }
  return shown;
}
