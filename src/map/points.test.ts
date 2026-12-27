import { expect, it } from "vitest";
import { createDraftStore, mapPoints } from "../chat/draft";
import type { MapLook, MapMark, Square } from "./look";
import {
  type LastPoint,
  normalizeArea,
  pointArea,
  pointAt,
  pointMark,
  spotInWords,
} from "./points";

const mark = (name: string, x: number, y: number, id: string | null = name): MapMark => ({
  kind: id ? "person" : "door",
  name,
  x,
  y,
  record: id ? { schema_id: "people", id } : undefined,
  leads_to: null,
  note: null,
});
const [ANN, BOB, DOOR] = [mark("ANN", 2, 2), mark("BOB", 2, 2), mark("Door", 5, 5, null)];
const lookOf = (id: string, marks: readonly MapMark[]): MapLook => ({
  map: { schema_id: "maps", id },
  name: `Map ${id}`,
  width: 8,
  height: 8,
  rows: Array(8).fill("........"),
  marks,
});
const DECK = lookOf("deck", [ANN, BOB, DOOR]);

function start() {
  const points = mapPoints(createDraftStore(), { isLoose: true });
  let last: LastPoint | null = null;
  return {
    points,
    click(at: Square, look = DECK) {
      const under = look.marks.filter(({ x, y }) => x === at.x && y === at.y);
      last = pointAt(points, look, at, under, last, true);
      return last?.n ?? null;
    },
    all: () => points.get().map((point) => `${pointMark(point.n)} ${spotInWords(point)}`),
  };
}
const [CROWD, BARE] = [
  { x: 2, y: 2 },
  { x: 0, y: 1 },
];

it("points at someone by their record, and at a door or bare ground by its square", () => {
  const { points, click } = start();
  for (const at of [CROWD, DOOR, BARE]) click(at);
  expect(points.get().map(({ n, name, record, at }) => [n, name, record?.id, at])).toEqual([
    [1, "ANN", "ANN", CROWD],
    [2, null, undefined, { x: 5, y: 5 }],
    [3, null, undefined, BARE],
  ]);
});

it("goes on to the next one when a shared square is clicked again", () => {
  const { click, all } = start();
  click(CROWD);
  expect(all()).toEqual(["① ANN"]);
  click(CROWD);
  expect(all()).toEqual(["① BOB"]);
  click(CROWD);
  expect(all()).toEqual(["① ANN"]);
});

it("gives the other one on a shared square their own point once you were elsewhere", () => {
  const { click, all } = start();
  for (const at of [CROWD, BARE, CROWD]) click(at);
  expect(all()).toEqual(["① ANN", "② 0 across, 1 down", "③ BOB"]);
  // Everyone there has one now, so nobody gets a second.
  click(CROWD);
  click(BARE);
  click(CROWD);
  expect(all()).toHaveLength(3);
});

it("places one point for a double click on one person, a door or bare ground", () => {
  for (const at of [DOOR, BARE]) {
    const { click, all } = start();
    click(at);
    click(at);
    expect(all()).toHaveLength(1);
  }
});

it("takes the lowest free number, and stops at nine", () => {
  const { points, click, all } = start();
  for (let x = 0; x < 8; x++) click({ x, y: 7 });
  expect(click({ x: 0, y: 6 })).toBe(9);
  expect(click({ x: 1, y: 6 })).toBeNull();
  points.remove(4);
  expect(click({ x: 1, y: 6 })).toBe(4);
  expect(all()[3]).toBe("④ 1 across, 6 down");
});

it("keeps the same square on two maps apart", () => {
  const { points, click } = start();
  click(BARE);
  click(BARE, lookOf("hold", []));
  expect(points.get().map(({ n, mapName }) => [n, mapName])).toEqual([
    [1, "Map deck"],
    [2, "Map hold"],
  ]);
});

it("takes over where someone stands in a newer version, and leaves the others where they were", () => {
  const { points, click } = start();
  for (const at of [CROWD, BARE]) click(at);
  const before = points.get();
  points.follow(DECK);
  expect(points.get()).toBe(before);
  points.follow(lookOf("hold", [{ ...ANN, x: 7 }]));
  expect(points.get()).toBe(before);
  points.follow(lookOf("deck", [{ ...ANN, x: 4 }]));
  expect(points.get().map(({ at }) => at.x)).toEqual([4, 0]);
  // Gone, they stay where they were last.
  points.follow(lookOf("deck", []));
  expect(points.get().map(({ at }) => at.x)).toEqual([4, 0]);
});

it("normalizes an area whichever way you drag, deduplicates it, and treats one square as a single point", () => {
  expect(normalizeArea({ x: 8, y: 9 }, { x: 3, y: 4 })).toEqual({
    at: { x: 3, y: 4 },
    to: { x: 8, y: 9 },
  });
  expect(normalizeArea({ x: 4, y: 4 }, { x: 4, y: 4 })).toEqual({
    at: { x: 4, y: 4 },
    to: null,
  });
  const { points, all } = start();
  let last: LastPoint | null = null;
  last = pointArea(points, DECK, { x: 6, y: 5 }, { x: 1, y: 2 }, [], last, true);
  expect(all()).toEqual(["① 1 across, 2 down to 6 across, 5 down"]);
  // Same corners in opposite order do not create a duplicate area point.
  last = pointArea(points, DECK, { x: 1, y: 2 }, { x: 6, y: 5 }, [], last, true);
  expect(all()).toHaveLength(1);
  // Start and end on the same square fall back to a single point (person if present).
  last = pointArea(points, DECK, CROWD, CROWD, [ANN, BOB], last, true);
  expect(all()).toEqual(["① 1 across, 2 down to 6 across, 5 down", "② ANN"]);
});
