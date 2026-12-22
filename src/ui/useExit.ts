import { type RefObject, useLayoutEffect, useState } from "react";

/** True while open, and until the element's closing transitions have finished. */
export function useExit(open: boolean, ref: RefObject<HTMLElement | null>): boolean {
  const [present, setPresent] = useState(open);
  if (open && !present) setPresent(true);

  useLayoutEffect(() => {
    if (open) return;
    const running = ref.current?.getAnimations?.({ subtree: true }) ?? [];
    if (running.length === 0) {
      setPresent(false);
      return;
    }
    let current = true;
    // A cancelled transition rejects, and also means there is nothing left to wait for.
    void Promise.allSettled(running.map((animation) => animation.finished)).then(() => {
      if (current) setPresent(false);
    });
    return () => {
      current = false;
    };
  }, [open, ref]);

  return open || present;
}
