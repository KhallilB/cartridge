import { useEffect, useState } from "react";

/** Long enough to outlast typing a number or stepping through several. */
const SETTLE_MS = 600;

/** The latest text, once it has stopped changing. Null means wait for the next one. */
export function useSettled(text: string | null): string {
  const [settled, setSettled] = useState("");
  useEffect(() => {
    if (text === null) return;
    const timer = setTimeout(() => setSettled(text), SETTLE_MS);
    return () => clearTimeout(timer);
  }, [text]);
  return settled;
}
