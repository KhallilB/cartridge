import type { RecordRef } from "../outcome/model";
import type { Rect } from "./camera";
import { type MapLook, type MapMark, type MapSize, type Square, refKey } from "./look";
import { METATILE_PX } from "./mapModel";
import { groundAt, inWords, sameSquare } from "./place";

export const MOST_POINTS = 9;

/** What a point is on: someone by their record, a square, or a normalized area (`at` to `to`). */
export interface Spot {
  readonly mapId: string;
  readonly mapName: string;
  /** Where the game has them, or the top-left corner of an area. */
  readonly at: Square;
  /** Bottom-right corner of an area, always normalized with `to.x >= at.x` and `to.y >= at.y`. */
  readonly to?: Square | null;
  readonly name: string | null;
  readonly record: RecordRef | null;
}
export interface MapPoint extends Spot {
  /** From 1 to 9. */
  readonly n: number;
  /** Not part of a message, so it stays until it is cleared. */
  readonly isLoose?: boolean;
}

/** The points of the message being written. Whoever holds the message decides which there are. */
export interface MapPoints {
  /** In the order of their numbers, and the same list until one of them changes. */
  get(): readonly MapPoint[];
  subscribe(listener: () => void): () => void;
  /** True once all nine numbers are taken, including numbers typed into the message. */
  isFull(): boolean;
  /** Gives the message box keyboard focus when it is in view. */
  focus(): void;
  /** Gives it the lowest free number. Null when there is none. */
  place(spot: Spot, byPointer: boolean): number | null;
  change(n: number, spot: Spot): void;
  remove(...numbers: readonly number[]): void;
  /** Takes over where people are and what they are called in a newer version. */
  follow(look: MapLook): void;
}

/** "①" to "⑨". */
export const pointMark = (n: number) => String.fromCodePoint(0x245f + n);

/** Orders two corners so `at` is top-left and `to` is bottom-right; null when both are one square. */
export function normalizeArea(
  a: Square,
  b: Square,
): { readonly at: Square; readonly to: Square | null } {
  const at = { x: Math.min(a.x, b.x), y: Math.min(a.y, b.y) };
  const end = { x: Math.max(a.x, b.x), y: Math.max(a.y, b.y) };
  return sameSquare(at, end) ? { at, to: null } : { at, to: end };
}

/** Clamps a square inside the map's dimensions. */
export const clampSquare = ({ width, height }: MapSize, { x, y }: Square): Square => ({
  x: Math.min(Math.max(0, width - 1), Math.max(0, x)),
  y: Math.min(Math.max(0, height - 1), Math.max(0, y)),
});

/** Map-pixel rectangle covering both corners of a normalized or unnormalized area. */
export function areaRect(a: Square, b: Square): Rect {
  const { at, to } = normalizeArea(a, b);
  const end = to ?? at;
  return {
    x: at.x * METATILE_PX,
    y: at.y * METATILE_PX,
    w: (end.x - at.x + 1) * METATILE_PX,
    h: (end.y - at.y + 1) * METATILE_PX,
  };
}

/** Who or where it is, for the map's own words. */
export const spotInWords = ({ name, at, to }: Spot) =>
  name ?? (to ? `${inWords(at)} to ${inWords(to)}` : inWords(at));

type On = Pick<MapLook, "map" | "name" | "marks">;
/** A mark without a record can only be told by its square. */
const spotOn = ({ map, name: mapName }: On, { x, y }: Square, mark?: MapMark): Spot => ({
  mapId: map.id,
  mapName,
  at: { x, y },
  name: mark?.record ? mark.name : null,
  record: mark?.record ?? null,
});
const keyOf = ({ mapId, at, to, record }: Spot) =>
  `${mapId} ${record ? refKey(record) : to ? `${at.x},${at.y}..${to.x},${to.y}` : `${at.x},${at.y}`}`;

/** The point a click was about last, and the square it was on. */
export interface LastPoint {
  readonly n: number;
  readonly mapId: string;
  readonly at: Square;
}

/** Points at whoever is under a click, or at its square. Again on one square, the same point goes
 * on to the next one there. Nobody gets two. Null when there is no number left. */
export function pointAt(
  points: MapPoints,
  look: On,
  at: Square,
  under: readonly MapMark[],
  last: LastPoint | null,
  byPointer: boolean,
): LastPoint | null {
  const all = points.get();
  const pointOf = (spot: Spot) => all.find((point) => keyOf(point) === keyOf(spot));
  const isAgain = last?.mapId === look.map.id && sameSquare(last.at, at);
  const again = isAgain ? all.find(({ n }) => n === last.n) : undefined;
  const here =
    under.length > 0 ? under.map((mark) => spotOn(look, mark, mark)) : [spotOn(look, at)];
  const free = here.filter((spot) => [undefined, again].includes(pointOf(spot)));
  const turn = again ? free.findIndex((spot) => pointOf(spot) === again) : -1;
  const spot = free[(turn + 1) % free.length];
  const had = here[0] && pointOf(spot ?? here[0]);
  const now = (n: number | null) => (n === null ? null : { n, mapId: look.map.id, at });
  if (!spot || had) {
    if (byPointer) points.focus();
    return now(had?.n ?? null);
  }
  if (!again) return now(points.place(spot, byPointer));
  if (byPointer) points.focus();
  points.change(again.n, spot);
  return now(again.n);
}

/** Places a normalized area point, or a single point when start and end are on the same square. */
export function pointArea(
  points: MapPoints,
  look: On,
  from: Square,
  to: Square,
  under: readonly MapMark[],
  last: LastPoint | null,
  byPointer: boolean,
): LastPoint | null {
  const box = normalizeArea(from, to);
  if (!box.to) return pointAt(points, look, box.at, under, last, byPointer);
  const spot: Spot = {
    mapId: look.map.id,
    mapName: look.name,
    at: box.at,
    to: box.to,
    name: null,
    record: null,
  };
  const had = points.get().find((point) => keyOf(point) === keyOf(spot));
  if (had) {
    if (byPointer) points.focus();
    return { n: had.n, mapId: look.map.id, at: box.at };
  }
  const n = points.place(spot, byPointer);
  return n === null ? null : { n, mapId: look.map.id, at: box.at };
}

/** Screen-reader announcement for the keyboard pointing cursor or active area stretch. */
export function cursorAnnouncement(
  look: MapLook,
  cursor: Square,
  anchor: Square | null,
  sanitize: (name: string) => string,
): string {
  if (anchor) {
    const { at, to } = normalizeArea(anchor, cursor);
    if (to) return `Area ${inWords(at)} to ${inWords(to)}`;
  }
  const here = look.marks.filter((mark) => sameSquare(mark, cursor));
  const names = here.map((mark) => sanitize(mark.name));
  return [...names, inWords(cursor), ...groundAt(look, cursor)].join(", ");
}

type LitSource = "uiHover" | "uiFocus" | "map" | "text";

/** Shared hover/focus highlight state between map markers, points bar, and composer chips/text. */
function createLitPoint() {
  const now: Record<LitSource, number | null> = {
    uiHover: null,
    uiFocus: null,
    map: null,
    text: null,
  };
  const listeners = new Set<() => void>();
  const emit = () => {
    for (const listener of listeners) listener();
  };
  return {
    any: (): number | null => now.uiHover ?? now.map ?? now.uiFocus ?? now.text,
    fromMap: (): number | null => now.map,
    set(source: LitSource, n: number | null) {
      if (now[source] === n) return;
      now[source] = n;
      emit();
    },
    prune(active: ReadonlySet<number>) {
      let changed = false;
      for (const source of ["uiHover", "uiFocus", "map", "text"] as const) {
        if (now[source] !== null && !active.has(now[source])) {
          now[source] = null;
          changed = true;
        }
      }
      if (changed) emit();
    },
    clearAll() {
      if (now.uiHover === null && now.uiFocus === null && now.map === null && now.text === null)
        return;
      now.uiHover = now.uiFocus = now.map = now.text = null;
      emit();
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

/** One shared point highlighter across the map canvas, points bar, and chat composer. */
export const litPoint = createLitPoint();
