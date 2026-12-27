import type { RecordRef } from "../outcome/model";
import { type MapLook, type MapMark, type Square, refKey } from "./look";
import { inWords, sameSquare } from "./place";

export const MOST_POINTS = 9;

/** What a point is on: someone by their record, or else a square. */
export interface Spot {
  readonly mapId: string;
  readonly mapName: string;
  /** Where the game has them. The map draws the point where they are seen. */
  readonly at: Square;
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

/** Who or where it is, for the map's own words. */
export const spotInWords = ({ name, at }: Spot) => name ?? inWords(at);

type On = Pick<MapLook, "map" | "name" | "marks">;
/** A mark without a record can only be told by its square. */
const spotOn = ({ map, name: mapName }: On, { x, y }: Square, mark?: MapMark): Spot => ({
  mapId: map.id,
  mapName,
  at: { x, y },
  name: mark?.record ? mark.name : null,
  record: mark?.record ?? null,
});
const keyOf = ({ mapId, at, record }: Spot) =>
  `${mapId} ${record ? refKey(record) : `${at.x},${at.y}`}`;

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
