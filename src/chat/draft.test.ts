import { expect, it, vi } from "vitest";
import type { Attachment } from "./context";
import { createDraftStore } from "./draft";

const bytes: Attachment = { kind: "bytes", start: 1, end: 2 };
const draft = (text: string) => ({ text, attachments: [bytes] });

it("keeps the text and what is attached, and says so to who listens", () => {
  const store = createDraftStore();
  const listener = vi.fn();
  const stop = store.subscribe(listener);
  store.set(draft("Half a"));
  store.set((now) => ({ ...now, text: `${now.text} thought` }));
  expect(store.get()).toEqual(draft("Half a thought"));
  expect(listener).toHaveBeenCalledTimes(2);
  stop();
  store.set(draft("Later"));
  expect(listener).toHaveBeenCalledTimes(2);
});

it("starts empty for each project", () => {
  createDraftStore().set(draft("For one"));
  expect(createDraftStore().get()).toEqual({ text: "", attachments: [] });
});
