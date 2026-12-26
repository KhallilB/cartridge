import { expect, it } from "vitest";
import { type SpriteSizes, markRect, marksUnder, spriteRect } from "./hit";
import type { MapMark } from "./look";

const mark = (name: string, x: number, y: number, kind: MapMark["kind"] = "person"): MapMark => ({
  kind,
  name,
  x,
  y,
  leads_to: null,
  note: null,
});
const TALL = { width: 16, height: 32 };
/** Who is at a point of the map, in its own pixels. The marks go in as they are painted. */
const under = (marks: readonly MapMark[], sprites: SpriteSizes, x: number, y: number) =>
  marksUnder(marks, sprites, { x, y }).map(({ name }) => name);

it("puts a sprite on the bottom of its square, in the middle", () => {
  expect(spriteRect({ x: 2, y: 3 }, { width: 32, height: 48 })).toEqual({
    x: 24,
    y: 16,
    w: 32,
    h: 48,
  });
  expect(spriteRect({ x: 2, y: 3 }, { width: 8, height: 8 })).toEqual({ x: 36, y: 56, w: 8, h: 8 });
});

it("takes a square and a sprite together, whichever is larger each way", () => {
  const [tall, small] = [mark("tall", 2, 3), mark("small", 2, 3)];
  const sprites = new Map([
    [tall, { width: 8, height: 40 }],
    [small, { width: 24, height: 8 }],
  ]);
  expect(markRect(tall, sprites)).toEqual({ x: 32, y: 24, w: 16, h: 40 });
  expect(markRect(small, sprites)).toEqual({ x: 28, y: 48, w: 24, h: 16 });
  expect(markRect(mark("plain", 2, 3), sprites)).toEqual({ x: 32, y: 48, w: 16, h: 16 });
});

it("finds someone by their head, and ends at the edge of their sprite", () => {
  const who = mark("who", 2, 3);
  const sprites = new Map([[who, TALL]]);
  for (const [x, y] of [
    [32, 32],
    [47, 63],
    [40, 40],
  ] as const)
    expect(under([who], sprites, x, y)).toEqual(["who"]);
  for (const [x, y] of [
    [40, 31],
    [31, 40],
    [48, 40],
    [40, 64],
  ] as const)
    expect(under([who], sprites, x, y)).toEqual([]);
});

it("finds whoever is in front first, and then those they hide", () => {
  const marks = [mark("behind", 2, 3), mark("under", 2, 4), mark("front", 2, 4)];
  const sprites = new Map(marks.map((each) => [each, TALL]));
  expect(under(marks, sprites, 40, 56)).toEqual(["front", "under", "behind"]);
  expect(under(marks, sprites, 40, 72)).toEqual(["front", "under"]);
  expect(under(marks, sprites, 40, 40)).toEqual(["behind"]);
});

it("finds a door where it is painted, then a face beside it, then the door by its square", () => {
  const marks = [mark("person", 2, 4), mark("door", 2, 3, "door")];
  const sprites = new Map([[marks[0] as MapMark, { width: 16, height: 24 }]]);
  // The door is painted from 36,52 to 44,60, and the face starts at 56.
  for (const [x, y] of [
    [36, 57],
    [43, 59],
  ] as const)
    expect(under(marks, sprites, x, y)).toEqual(["door", "person"]);
  for (const [x, y] of [
    [33, 57],
    [40, 61],
    [44, 58],
  ] as const)
    expect(under(marks, sprites, x, y)).toEqual(["person"]);
  expect(under(marks, sprites, 40, 53)).toEqual(["door"]);
  expect(under(marks, sprites, 33, 49)).toEqual(["door"]);
});

it("goes by the square where no sprite is, also beside a narrow one", () => {
  const [plain, thin, wide] = [mark("plain", 0, 0), mark("thin", 2, 0), mark("wide", 4, 0)];
  const marks = [plain, thin, wide];
  const sprites = new Map([
    [thin, { width: 8, height: 16 }],
    [wide, { width: 32, height: 16 }],
  ]);
  expect(under(marks, sprites, 1, 1)).toEqual(["plain"]);
  expect(under(marks, sprites, 33, 1)).toEqual(["thin"]);
  expect(under(marks, sprites, 57, 1)).toEqual(["wide"]);
  expect(under(marks, sprites, 90, 1)).toEqual([]);
});

it("finds someone where they are painted, not where they are on their way to", () => {
  const [who, other] = [mark("who", 2, 2), mark("other", 2, 3)];
  const sprites = new Map([[other, TALL]]);
  const placeOf = (one: MapMark) => (one === who ? { x: 4.5, y: 2 } : one);
  const at = (x: number, marks = [other, who]) => marksUnder(marks, sprites, { x, y: 40 }, placeOf);
  expect([at(40), at(80)]).toEqual([[other], [who]]);
  // Nobody is painted there yet, and it is theirs already.
  expect(at(40, [who])).toEqual([who]);
});
