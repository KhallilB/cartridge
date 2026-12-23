import { type RefObject, useLayoutEffect, useRef } from "react";
import { type Place, clearLeaving, leave, mergeInto, placeIn, slide } from "../ui/slide";

/** Long enough to see the colour cross before After moves. */
const COLOUR_FIRST_MS = 240;

interface Shown {
  readonly split: boolean;
  readonly version: number | undefined;
  readonly now: HTMLElement | null;
  readonly nowAt: Place | null;
  /** The middle of After, or of the only side, as a part of the whole width. */
  readonly middle: number;
}

const middleOf = ({ x, width }: Place) => x + width / 2;

/**
 * After slides out of Now, and back in when nothing is changed. Once a new version is on screen,
 * After takes Now's place instead. The side the person works in stays the same element throughout.
 */
export function useSplit(split: boolean, version: number | undefined) {
  const live: RefObject<HTMLElement | null> = useRef(null);
  const now: RefObject<HTMLElement | null> = useRef(null);
  const last = useRef<Shown | null>(null);
  useLayoutEffect(() => {
    const [el, box] = [live.current, live.current?.parentElement];
    if (!el || !box) return;
    const before = last.current;
    if (before?.split === split) {
      last.current = { ...before, version };
      return;
    }
    const whole = Math.max(1, box.offsetWidth);
    const at = placeIn(el, box);
    const nowAt = now.current && placeIn(now.current, box);
    last.current = { split, version, now: now.current, nowAt, middle: middleOf(at) / whole };
    if (!before) return;

    const from = before.middle * whole;
    const wasLeaving = clearLeaving(box);
    const isNew = !split && version !== before.version;
    slide(el, { x: from - middleOf(at), y: 0 }, split ? "arrive" : isNew ? "settle" : "press", {
      delayMs: isNew ? COLOUR_FIRST_MS : 0,
    });
    if (now.current && nowAt)
      slide(now.current, { x: from - middleOf(nowAt), y: 0 }, "arrive", { insteadOf: wasLeaving });
    if (!before.now || !before.nowAt || split) return;
    if (isNew) leave(before.now, box, before.nowAt, "fade");
    else {
      const x = middleOf(at) - before.nowAt.width / 2;
      mergeInto(before.now, box, before.nowAt, { x, y: at.y });
    }
  }, [split, version]);
  return { live, now };
}
