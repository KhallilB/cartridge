import { useState } from "react";

/** Which values stand out: the one under the pointer and the one with focus. */
export interface Highlight {
  readonly has: (field: string) => boolean;
  readonly onHover: (field: string | null) => void;
  readonly onFocus: (field: string | null) => void;
}

export function useHighlight(): Highlight {
  const [hovered, onHover] = useState<string | null>(null);
  const [focused, onFocus] = useState<string | null>(null);
  return { has: (field) => field === hovered || field === focused, onHover, onFocus };
}
