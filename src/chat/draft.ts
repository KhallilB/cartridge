import type { RefObject, SetStateAction } from "react";
import { refKey } from "../map/look";
import { type MapPoint, type MapPoints, pointMark } from "../map/points";
import type { Draft } from "./Composer";
import { attachmentKey } from "./context";
import { eraseNumber, freeNumber, pointsInText, renumber, typeNumber } from "./points";

const NO_POINTS: readonly MapPoint[] = [];
export const EMPTY_DRAFT: Draft = { text: "", attachments: [] };

/** What goes when it is sent, and what stays: the points that are only on the map. */
export function tearOff({ points = NO_POINTS, ...draft }: Draft) {
  const [sent, left] = [false, true].map((is) => points.filter((p) => Boolean(p.isLoose) === is));
  return { sent: { ...draft, points: sent }, left: { ...EMPTY_DRAFT, points: left } };
}

/** One message out of two, with what both have attached only once. The second one's points get
 * other numbers where both have the same. */
export const joinDrafts = (first: Draft, then: Draft): Draft => {
  const had = new Set(first.attachments.map(attachmentKey));
  const next = renumber(first.text, then.text, then.points ?? NO_POINTS);
  const isFree = ({ n }: MapPoint) => !next.points.some((point) => point.n === n);
  return {
    text: next.text.trim() === "" ? first.text : `${first.text}\n${next.text}`,
    points: [...(first.points ?? NO_POINTS).filter(isFree), ...next.points],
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
  /** Where it is written, which knows where the caret is. */
  readonly box: RefObject<HTMLTextAreaElement | null>;
  subscribe(listener: () => void): () => void;
}

const tied = (point: MapPoint, text: string): MapPoint =>
  text.includes(pointMark(point.n)) ? { ...point, isLoose: false } : point;

export function createDraftStore(): DraftStore {
  let draft = EMPTY_DRAFT;
  let points = NO_POINTS;
  const listeners = new Set<() => void>();
  return {
    get: () => draft,
    set(next) {
      draft = typeof next === "function" ? next(draft) : next;
      const { text, points: known = NO_POINTS } = draft;
      // Written into the message, a point is a part of it.
      if (known.some((point) => point.isLoose && text.includes(pointMark(point.n))))
        draft = { ...draft, points: known.map((point) => tied(point, text)) };
      const now = pointsInText(text, draft.points ?? NO_POINTS);
      if (now.length !== points.length || now.some((point, i) => point !== points[i])) points = now;
      for (const listener of listeners) listener();
    },
    points: () => points,
    box: { current: null },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

/** Takes points away, and their numbers out of the text. */
export function removePoints(store: DraftStore, numbers: readonly number[]) {
  const isGone = ({ n, isLoose }: MapPoint) => isLoose && numbers.includes(n);
  store.set((now) => ({ ...now, points: now.points?.filter((point) => !isGone(point)) }));
  for (const n of numbers) {
    if (!store.get().text.includes(pointMark(n))) continue;
    if (store.box.current) eraseNumber(store.box.current, n);
    else store.set((now) => ({ ...now, text: now.text.replaceAll(pointMark(n), "") }));
  }
}

export interface PlacesPoints {
  /** They stay on the map alone, as there is no agent to write to. */
  readonly isLoose: boolean;
}

/** True when the message box is visible and not covered by a narrow side panel. */
export function isBoxInView(box: HTMLTextAreaElement | null): boolean {
  if (!box || !box.isConnected || box.disabled || box.closest("[hidden], [inert]")) return false;
  const centre = box.closest<HTMLElement>(".ws-centre");
  if (!centre) return true;
  if (
    centre.style.pointerEvents === "none" ||
    centre.style.opacity === "0" ||
    centre.style.zIndex === "0"
  )
    return false;
  const panes = centre.closest<HTMLElement>(".ws-panes");
  const drawer = panes?.querySelector<HTMLElement>(":scope > .ws-drawer");
  if (!drawer || drawer.hidden || drawer.hasAttribute("inert")) return true;
  if (panes?.dataset.filled === "over") return true;
  if (centre.closest(".ws-shell")?.getAttribute("data-wide") === "true") return true;
  const [a, b] = [box.getBoundingClientRect(), drawer.getBoundingClientRect()];
  const hasRects = a.width > 0 && a.height > 0 && b.width > 0 && b.height > 0;
  return hasRects
    ? a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top
    : false;
}

/** The points of the message in `store`, for the map. */
export function mapPoints(store: DraftStore, { isLoose }: PlacesPoints): MapPoints {
  const update = (change: (points: readonly MapPoint[]) => readonly MapPoint[]) =>
    store.set((now) => ({ ...now, points: change(now.points ?? NO_POINTS) }));
  const focusBox = () => {
    const box = store.box.current;
    if (!isLoose && isBoxInView(box)) box?.focus({ preventScroll: true });
  };
  return {
    get: store.points,
    subscribe: store.subscribe,
    isFull() {
      const { text, points = NO_POINTS } = store.get();
      return freeNumber(text, points) === null;
    },
    focus: focusBox,
    place(spot, byPointer) {
      if (byPointer) focusBox();
      const { text, points = NO_POINTS } = store.get();
      const n = freeNumber(text, points);
      if (n === null) return null;
      // Known before its number is written, which is what makes it count.
      update((points) => [...points.filter((point) => point.n !== n), { ...spot, n, isLoose }]);
      const box = store.box.current;
      if (isLoose) return n;
      if (!box) store.set((now) => ({ ...now, text: `${now.text} ${pointMark(n)}`.trimStart() }));
      else typeNumber(box, n);
      return n;
    },
    change: (n, spot) =>
      update((points) => points.map((point) => (point.n === n ? { ...point, ...spot } : point))),
    remove: (...numbers) => removePoints(store, numbers),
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
