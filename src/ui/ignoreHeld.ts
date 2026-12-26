import type { KeyboardEvent } from "react";

/** Enter held down presses a button again and again, also one that takes the focus by then. */
export const ignoreHeld = (e: KeyboardEvent) => {
  if (e.repeat && e.key === "Enter") e.preventDefault();
};
