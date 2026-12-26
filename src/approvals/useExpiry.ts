import { useEffect, useReducer } from "react";

/** The longest to wait before the clock is looked at again, as timers stand still during sleep. */
const MAX_WAIT = 60_000;

/** Draws again when this time comes, in seconds, or when the second value is called. The first one
 * changes with it. */
export function useExpiry(expiresAt: number | null): readonly [times: number, check: () => void] {
  const [times, draw] = useReducer((times: number) => times + 1, 0);
  useEffect(() => {
    if (expiresAt === null) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const wait = () => {
      const left = expiresAt * 1000 - Date.now();
      if (left > 0) timer = setTimeout(check, Math.min(left, MAX_WAIT));
      return left > 0;
    };
    // A timer can go off a little before the clock gets there.
    const check = () => wait() || draw();
    wait();
    return () => clearTimeout(timer);
  }, [expiresAt]);
  return [times, draw];
}
