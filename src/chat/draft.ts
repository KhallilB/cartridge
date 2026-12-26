import type { SetStateAction } from "react";
import type { Draft } from "./Composer";
import { attachmentKey } from "./context";

export const EMPTY_DRAFT: Draft = { text: "", attachments: [] };

/** One message out of two, with what both have attached only once. */
export const joinDrafts = (first: Draft, then: Draft): Draft => {
  const had = new Set(first.attachments.map(attachmentKey));
  return {
    text: `${first.text}\n${then.text}`,
    attachments: [
      ...first.attachments,
      ...then.attachments.filter((item) => !had.has(attachmentKey(item))),
    ],
  };
};

/** The message being written, for as long as its project is open. Only the chat listens to it, as
 * a key typed must not draw the whole app again. */
export interface DraftStore {
  get(): Draft;
  set(next: SetStateAction<Draft>): void;
  subscribe(listener: () => void): () => void;
}

export function createDraftStore(): DraftStore {
  let draft = EMPTY_DRAFT;
  const listeners = new Set<() => void>();
  return {
    get: () => draft,
    set(next) {
      draft = typeof next === "function" ? next(draft) : next;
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
