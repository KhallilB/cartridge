import { useEffect, useState } from "react";

/** Most answers arrive well before this, so a quick one never says it is waiting. */
const SLOW_MS = 1000;

/** True once the answer to the latest `question` has taken long, until there is no more waiting. */
export function useSlow(waiting: boolean, question: string): boolean {
  const [slow, setSlow] = useState(false);
  if (slow && !waiting) setSlow(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: each question starts the wait again.
  useEffect(() => {
    if (!waiting) return;
    const timer = setTimeout(() => setSlow(true), SLOW_MS);
    return () => clearTimeout(timer);
  }, [waiting, question]);
  return waiting && slow;
}
