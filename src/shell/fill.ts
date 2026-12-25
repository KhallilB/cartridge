import type { Box } from "./layout";

/** A side panel that fills the window, for what is in it to lay itself out by. */
export interface Filled {
  /** How wide the panel is inside in its own place, and how wide over the whole window. */
  readonly rest: number;
  readonly wide: number;
  /** What floats over it, seen from the corner of `space`. */
  readonly float: Box;
  readonly space: Element;
}

/** Shared by the shell, which moves the panel, and what is in the panel. Null in its own place. */
export interface Fill {
  get(): Filled | null;
  set(next: Filled | null): void;
  subscribe(listener: () => void): () => void;
}

export function createFill(): Fill {
  let filled: Filled | null = null;
  const listeners = new Set<() => void>();
  return {
    get: () => filled,
    set(next) {
      if (next === filled) return;
      filled = next;
      for (const listener of listeners) listener();
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
