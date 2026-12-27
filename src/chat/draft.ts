import type { SetStateAction } from "react";
import { refKey } from "../map/look";
import { MOST_POINTS, type MapPoint, type MapPoints, type Spot } from "../map/points";
import type { Draft } from "./Composer";
import { attachmentKey } from "./context";

const NO_POINTS: readonly MapPoint[] = [];
export const EMPTY_DRAFT: Draft = { text: "", attachments: [] };

/** One message out of two, with what both have attached only once. */
export const joinDrafts = (first: Draft, then: Draft): Draft => {
  const had = new Set(first.attachments.map(attachmentKey));
  return {
    text: `${first.text}\n${then.text}`,
    attachments: [
      ...first.attachments,
      ...then.attachments.filter((item) => !had.has(attachmentKey(item))),
    ],
  };
};

/** The message being written, for as long as its project is open. Only the chat listens to it, as
 * a key typed must not draw the whole app again. */
export interface DraftStore {
  get(): Draft;
  set(next: SetStateAction<Draft>): void;
  /** The points there are, and the same list until one of them changes. */
  points(): readonly MapPoint[];
  subscribe(listener: () => void): () => void;
}

export function createDraftStore(): DraftStore {
  let draft = EMPTY_DRAFT;
  let points = NO_POINTS;
  const listeners = new Set<() => void>();
  return {
    get: () => draft,
    set(next) {
      draft = typeof next === "function" ? next(draft) : next;
      const now = [...(draft.points ?? NO_POINTS)].sort((a, b) => a.n - b.n);
      if (now.length !== points.length || now.some((point, i) => point !== points[i])) points = now;
      for (const listener of listeners) listener();
    },
    points: () => points,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

/** The points of the message in `store`, for the map. */
export function mapPoints(store: DraftStore): MapPoints {
  const update = (change: (points: readonly MapPoint[]) => readonly MapPoint[]) =>
    store.set((now) => ({ ...now, points: change(now.points ?? NO_POINTS) }));
  return {
    get: store.points,
    subscribe: store.subscribe,
    place(spot: Spot) {
      const taken = new Set(store.points().map(({ n }) => n));
      const n = Array.from({ length: MOST_POINTS }, (_, i) => i + 1).find((n) => !taken.has(n));
      if (n === undefined) return null;
      update((points) => [...points, { ...spot, n, isLoose: true }]);
      return n;
    },
    change: (n, spot) =>
      update((points) => points.map((point) => (point.n === n ? { ...point, ...spot } : point))),
    remove: (...numbers) => update((points) => points.filter(({ n }) => !numbers.includes(n))),
    follow({ map, marks }) {
      const latest = (point: MapPoint) => {
        const { mapId, at, name, record } = point;
        const is = marks.find(
          (mark) => record && mark.record && refKey(mark.record) === refKey(record),
        );
        if (mapId !== map.id || !is) return point;
        if (is.x === at.x && is.y === at.y && is.name === name) return point;
        return { ...point, at: { x: is.x, y: is.y }, name: is.name };
      };
      update((points) => points.map(latest));
    },
  };
}
