import { type RefObject, useLayoutEffect, useRef } from "react";
import { CLEARS_MS, type Leaving, type Place, join, leave, placeIn, slide } from "./slide";

interface Seen {
  readonly width: number;
  readonly places: ReadonlyMap<HTMLElement, Place>;
}

/** A list that goes away with its last card leaves as that card does. */
function howItLeaves(row: HTMLElement): Leaving {
  const says = row.dataset.leave ?? row.querySelector<HTMLElement>("[data-leave]")?.dataset.leave;
  return (says as Leaving | undefined) ?? "fade";
}

const rowsIn = (el: HTMLElement, rows: string) =>
  [...el.querySelectorAll<HTMLElement>(rows)].filter((row) => !row.matches(".crt-leaving"));

const see = (el: HTMLElement, rows: readonly HTMLElement[]): Seen => ({
  width: el.offsetWidth,
  places: new Map(rows.map((row) => [row, placeIn(row, el)])),
});

function makeRoom(el: HTMLElement, before: Seen, rows: readonly HTMLElement[]): Seen {
  const now = see(el, rows);
  // A pane being dragged moves everything, and has to follow the pointer exactly.
  if (now.width !== before.width) return now;
  const gone = new Set([...before.places.keys()].filter((row) => !row.isConnected));
  /** A row drawn anew for the same value is still that row. */
  const drawnAnew = ({ dataset: { field } }: HTMLElement) =>
    field === undefined ? undefined : [...gone].find((row) => row.dataset.field === field);
  const was = new Map(rows.map((row) => [row, before.places.has(row) ? row : drawnAnew(row)]));
  for (const old of was.values()) if (old) gone.delete(old);

  let delayMs = 0;
  for (const row of gone) {
    const [how, place] = [howItLeaves(row), before.places.get(row)];
    if (place) leave(row, el, place, how);
    delayMs = Math.max(delayMs, CLEARS_MS[how]);
  }
  for (const [row, { y }] of now.places) {
    const old = was.get(row);
    const from = old && before.places.get(old);
    if (from && from.y !== y)
      slide(row, { x: 0, y: from.y - y }, "settle", { delayMs, insteadOf: old });
    // A list that was empty has only just been read, so nothing in it is new.
    if (!from && before.places.size > 0) join(row);
  }
  return now;
}

/**
 * When something in `box` grows, joins or leaves, the parts `rows` selects slide to their new
 * places together. One that left fades, or goes the way its `data-leave` says.
 */
export function useMakeRoom(box: RefObject<HTMLElement | null>, rows = ":scope > *") {
  const seen = useRef<Seen | null>(null);
  // A list can change and keep its size. Places are only read then, not on every keystroke.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const [before, now] = [seen.current, rowsIn(el, rows)];
    const known = [...(before?.places.keys() ?? [])];
    if (before && known.length === now.length && now.every((row, i) => row === known[i])) return;
    seen.current = before ? makeRoom(el, before, now) : see(el, now);
  });
  useLayoutEffect(() => {
    const el = box.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    // This runs after layout and before drawing, so nobody sees the jump it hides.
    const observer = new ResizeObserver(() => {
      if (seen.current) seen.current = makeRoom(el, seen.current, rowsIn(el, rows));
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [box, rows]);
}
