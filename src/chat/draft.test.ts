// @vitest-environment jsdom
import { expect, it, vi } from "vitest";
import type { MapPoint } from "../map/points";
import type { Attachment } from "./context";
import { createDraftStore, isBoxInView, joinDrafts, mapPoints } from "./draft";
import { checkPoints } from "./points";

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

const spot = (x: number) => ({
  mapId: "deck",
  mapName: "Deck",
  at: { x, y: 0 },
  name: null,
  record: null,
});
const at = (n: number, x: number): MapPoint => ({ ...spot(x), n });
const squares = (points: readonly MapPoint[] = []) => points.map(({ n, at }) => [n, at.x]);

it("gives a message that comes back its own numbers, and those of the next one others", () => {
  const first = { text: "Swap ① and ②", attachments: [], points: [at(1, 10), at(2, 20)] };
  const then = { text: "Then ② to ①, or ⑤", attachments: [], points: [at(1, 30), at(2, 40)] };
  const both = joinDrafts(first, then);
  expect(both.text).toBe("Swap ① and ②\nThen ④ to ③, or ⑤");
  const store = createDraftStore();
  store.set(both);
  expect(squares(store.points())).toEqual([
    [1, 10],
    [2, 20],
    [3, 30],
    [4, 40],
  ]);
});

it("says in words where a tenth point of two messages was", () => {
  const all = [1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => at(n, n));
  const first = { text: "①②③④⑤⑥⑦⑧⑨", attachments: [], points: all };
  const both = joinDrafts(first, { text: "and ①", attachments: [], points: [at(1, 30)] });
  expect(both.text).toBe("①②③④⑤⑥⑦⑧⑨\nand (30 across, 0 down on Deck)");
});

it("holds the same list of points until one of them changes", () => {
  const store = createDraftStore();
  const points = mapPoints(store, { isLoose: false });
  store.set((now) => ({ ...now, text: "Go to" }));
  // With no message box on screen it goes to the end.
  points.place(spot(4), true);
  expect(store.get().text).toBe("Go to ①");
  const before = store.points();
  store.set((now) => ({ ...now, text: `${now.text}!` }));
  expect(store.points()).toBe(before);
  store.set((now) => ({ ...now, text: "Go" }));
  expect(store.points()).toEqual([]);
});

it("joinDrafts preserves sent text cleanly when the current box is empty", () => {
  const sent = {
    text: "Move ① there",
    attachments: [bytes],
    points: [at(1, 10)],
  };
  expect(joinDrafts(sent, { text: "", attachments: [] })).toEqual({
    text: "Move ① there",
    attachments: [bytes],
    points: [at(1, 10)],
  });
  expect(joinDrafts(sent, { text: "   ", attachments: [] })).toEqual({
    text: "Move ① there",
    attachments: [bytes],
    points: [at(1, 10)],
  });
  const loose: MapPoint = { ...at(1, 20), isLoose: true };
  const merged = joinDrafts(sent, { text: "", attachments: [], points: [loose] });
  expect(merged.text).toBe("Move ① there");
  expect(squares(merged.points)).toEqual([
    [1, 10],
    [2, 20],
  ]);
});

it("treats the message box as hidden while narrow full-window entrance keeps centre under drawer", () => {
  document.body.innerHTML = `
    <div class="ws-shell" data-wide="false">
      <div class="ws-panes" data-filled="over">
        <div class="ws-drawer"></div>
        <div class="ws-centre"><textarea></textarea></div>
      </div>
    </div>
  `;
  const centre = document.querySelector(".ws-centre") as HTMLElement;
  const box = document.querySelector("textarea") as HTMLTextAreaElement;
  expect(isBoxInView(box)).toBe(true);
  centre.style.zIndex = "0";
  expect(isBoxInView(box)).toBe(false);
  centre.style.zIndex = "";
  expect(isBoxInView(box)).toBe(true);
  document.body.innerHTML = "";
});

it("distinguishes a missing map from a failed map read in checkPoints warnings", async () => {
  const missing = await checkPoints([at(1, 2)], [], async () => {
    throw { code: "NOT_FOUND", message: "no such map" };
  });
  expect(missing.attachments).toEqual([]);
  expect(missing.warnings).toEqual([
    "① 2 across, 0 down on Deck wasn't sent because that map is gone.",
  ]);
  const busy = await checkPoints([at(2, 3)], [], async () => {
    throw new Error("it took too long");
  });
  expect(busy.attachments).toEqual([]);
  expect(busy.warnings).toEqual([
    "② 3 across, 0 down on Deck couldn't be checked, so it wasn't sent.",
  ]);
});
