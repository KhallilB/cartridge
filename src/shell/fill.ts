import type { Box } from "./layout";

/** A side panel that fills the window, for what is in it to lay itself out by. */
export interface Filled {
  /** False once it is on its way back. */
  readonly full: boolean;
  /** How wide the panel is inside in its own place, and how wide over the whole window. */
  readonly rest: number;
  readonly wide: number;
  /** What floats over it, seen from the corner of `space`. */
  readonly float: Box;
  readonly space: Element;
}

/** Shared by the shell, which moves the panel, and what is in the panel. Null in its own place. */
export interface Fill {
  /** The same object for as long as only `at` changes. */
  get(): Filled | null;
  /** How far it is from its own place, 0, to the whole window, 1. */
  at(): number;
  set(next: Filled | null, at: number): void;
  subscribe(listener: () => void): () => void;
}

export function createFill(): Fill {
  let filled: Filled | null = null;
  let now = 0;
  const listeners = new Set<() => void>();
  return {
    get: () => filled,
    at: () => now,
    set(next, at) {
      if (next === filled && at === now) return;
      filled = next;
      now = at;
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
