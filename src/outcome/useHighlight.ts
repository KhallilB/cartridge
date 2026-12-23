import { useState } from "react";

/** Which values stand out: the one under the pointer and the one with focus. */
export interface Highlight {
  readonly has: (field: string) => boolean;
  /** The one the highlight glides to. There is only one, so the pointer comes first. */
  readonly at: string | null;
  readonly onHover: (field: string | null) => void;
  readonly onFocus: (field: string | null) => void;
}

export function useHighlight(): Highlight {
  const [hovered, onHover] = useState<string | null>(null);
  const [focused, onFocus] = useState<string | null>(null);
  return {
    has: (field) => field === hovered || field === focused,
    at: hovered ?? focused,
    onHover,
    onFocus,
  };
}
