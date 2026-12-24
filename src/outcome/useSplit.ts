import { type RefObject, useLayoutEffect, useRef } from "react";
import { type Place, clearLeaving, join, leave, mergeInto, placeIn, slide } from "../ui/slide";

/** Long enough to see the colour cross before After moves. */
const COLOUR_FIRST_MS = 240;

interface Shown {
  readonly split: boolean;
  readonly savedAt: number | undefined;
  readonly now: HTMLElement | null;
  /** Its place when After came out, and how wide both were together. */
  readonly nowAt: Place | null;
  readonly whole: number;
}

const middleOf = ({ x, width }: Place) => x + width / 2;

/**
 * After slides out of Now, and back in when nothing is changed. Once the change is saved, which
 * `savedAt` says, After takes Now's place instead. The side the person works in stays the same
 * element throughout.
 */
export function useSplit(split: boolean, savedAt: number | undefined) {
  const live: RefObject<HTMLElement | null> = useRef(null);
  const now: RefObject<HTMLElement | null> = useRef(null);
  const last = useRef<Shown | null>(null);
  useLayoutEffect(() => {
    const [el, box] = [live.current, live.current?.parentElement];
    if (!el || !box) return;
    const before = last.current;
    if (before?.split === split) {
      last.current = { ...before, savedAt };
      return;
    }
    const whole = box.offsetWidth;
    const at = placeIn(el, box);
    const cameTo = now.current && placeIn(now.current, box);
    last.current = { split, savedAt, now: now.current, nowAt: cameTo, whole };
    if (!before) return;

    const wasLeaving = clearLeaving(box);
    if (split) {
      slide(el, { x: whole / 2 - middleOf(at), y: 0 }, "arrive");
      if (now.current && cameTo)
        slide(now.current, { x: whole / 2 - middleOf(cameTo), y: 0 }, "arrive", {
          insteadOf: wasLeaving,
        });
      return;
    }
    if (!before.now || !before.nowAt) return;
    // The pane may be wider or narrower since, and each side gets half of that.
    const width = before.nowAt.width + (whole - before.whole) / 2;
    const nowAt = { ...before.nowAt, width };
    const saved = savedAt !== before.savedAt;
    const delayMs = saved ? COLOUR_FIRST_MS : 0;
    // The two sides mirror each other.
    const from = whole - middleOf(nowAt);
    slide(el, { x: from - middleOf(at), y: 0 }, saved ? "settle" : "press", { delayMs });
    // Wider than what it replaces, so it would be cut off before it is back in the middle.
    const caption = el.querySelector("figcaption");
    if (caption) join(caption, delayMs);
    if (saved) leave(before.now, box, nowAt, "fade");
    else mergeInto(before.now, box, nowAt, { x: middleOf(at) - nowAt.width / 2, y: at.y });
  }, [split, savedAt]);
  return { live, now };
}
