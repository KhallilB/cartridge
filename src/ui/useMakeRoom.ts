import { type RefObject, useLayoutEffect } from "react";
import { CLEARS_MS, type Leaving, type Place, join, leave, placeIn, slide } from "./slide";

/** A list that goes away with its last card leaves as that card does. */
function howItLeaves(row: HTMLElement): Leaving {
  const says = row.dataset.leave ?? row.querySelector<HTMLElement>("[data-leave]")?.dataset.leave;
  return (says as Leaving | undefined) ?? "fade";
}

/**
 * When something in `box` grows, joins or leaves, the parts `rows` selects slide to their new
 * places together. One that left fades, or goes the way its `data-leave` says.
 */
export function useMakeRoom(box: RefObject<HTMLElement | null>, rows = ":scope > *") {
  useLayoutEffect(() => {
    const el = box.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const read = () =>
      new Map<HTMLElement, Place>(
        [...el.querySelectorAll<HTMLElement>(rows)]
          .filter((row) => !row.classList.contains("crt-leaving"))
          .map((row) => [row, placeIn(row, el)]),
      );
    let width = el.offsetWidth;
    let places = read();
    // This runs after layout and before drawing, so nobody sees the jump it hides.
    const observer = new ResizeObserver(() => {
      const before = places;
      places = read();
      // A pane being dragged moves everything, and has to follow the pointer exactly.
      const dragged = el.offsetWidth !== width;
      width = el.offsetWidth;
      if (dragged) return;
      let delayMs = 0;
      for (const [row, was] of before) {
        if (row.isConnected) continue;
        const how = howItLeaves(row);
        leave(row, el, was, how);
        delayMs = Math.max(delayMs, CLEARS_MS[how]);
      }
      for (const [row, { y }] of places) {
        const was = before.get(row);
        if (was && was.y !== y) slide(row, { x: 0, y: was.y - y }, "settle", { delayMs });
        // A list that was empty has only just been read, so nothing in it is new.
        if (!was && before.size > 0) join(row);
      }
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [box, rows]);
}
