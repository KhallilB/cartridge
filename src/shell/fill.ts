import { useSyncExternalStore } from "react";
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
  /** Whether the window is large enough for it, so that it is worth offering. */
  hasRoom(): boolean;
  setRoom(room: boolean): void;
  set(next: Filled | null, at: number): void;
  subscribe(listener: () => void): () => void;
}

export function createFill(): Fill {
  let filled: Filled | null = null;
  let now = 0;
  let hasRoom = false;
  const listeners = new Set<() => void>();
  const tell = () => {
    for (const listener of listeners) listener();
  };
  return {
    get: () => filled,
    at: () => now,
    hasRoom: () => hasRoom,
    setRoom(room) {
      if (room === hasRoom) return;
      hasRoom = room;
      tell();
    },
    set(next, at) {
      if (next === filled && at === now) return;
      filled = next;
      now = at;
      tell();
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

const never = () => () => {};
export const useFillRoom = (fill: Fill | undefined): boolean =>
  useSyncExternalStore(fill?.subscribe ?? never, () => fill?.hasRoom() ?? false);
