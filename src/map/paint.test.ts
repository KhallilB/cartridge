// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import type { Direction } from "../outcome/model";
import type { Rect } from "./camera";
import type { MapLook, MapMark, Square } from "./look";
import {
  type Move,
  type PaintedPoint,
  type Past,
  type Suggested,
  composeScene,
  paintMap,
  paintPicture,
  watchColour,
  watchDensity,
} from "./paint";
import type { Lit } from "./place";

afterEach(() => vi.restoreAllMocks());

const person = (x: number, y: number, more: Partial<MapMark> = {}): MapMark => ({
  kind: "person",
  name: `P${x}${y}`,
  x,
  y,
  record: { schema_id: "people", id: `${x}-${y}` },
  leads_to: null,
  note: null,
  ...more,
});
const door = (x: number, y: number) => person(x, y, { kind: "door", record: undefined });
const size = (width: number, height: number) =>
  Object.assign(document.createElement("canvas"), { width, height });
const ART = size(160, 160);
const lookOf = (marks: readonly MapMark[]): MapLook => ({
  map: { schema_id: "maps", id: "deck" },
  name: "Deck",
  width: 10,
  height: 10,
  rows: Array(10).fill(".".repeat(10)),
  marks,
});

interface Options {
  readonly marks?: readonly MapMark[];
  readonly sprites?: ReadonlyMap<MapMark, HTMLCanvasElement>;
  readonly picked?: MapMark;
  readonly focused?: MapMark;
  readonly camera?: Readonly<{ cx: number; cy: number }>;
  readonly move?: Move;
  readonly lag?: Square;
  readonly lit?: readonly Lit[];
  readonly past?: Past;
  readonly dim?: Readonly<{ rect: Rect; by: number }>;
  readonly suggested?: readonly Suggested[];
  readonly points?: readonly PaintedPoint[];
  readonly draftArea?: Rect;
  readonly cursor?: Square;
}
type Call = readonly [what: string, args: readonly unknown[], style: Record<string, unknown>];

/** Every drawing call at a zoom, with the map's corner at the canvas's own. */
function draw(zoom: number, options: Options = {}) {
  const { marks = [], sprites = new Map(), picked, focused, move, lag } = options;
  const { camera = { cx: 80, cy: 80 } } = options;
  const calls: Call[] = [];
  const style: Record<string, unknown> = { imageSmoothingEnabled: true };
  const context = new Proxy(style, {
    get: (known, name: string) =>
      name in known
        ? known[name]
        : (...args: unknown[]) => {
            if (name === "setLineDash") style.dash = args[0];
            calls.push([name, args, { ...known }]);
            return { addColorStop: () => {} };
          },
  });
  const canvas = document.createElement("canvas");
  canvas.style.color = "rgb(1, 2, 3)";
  vi.spyOn(canvas, "getContext").mockReturnValue(context as unknown as null);
  const scene = composeScene(ART, lookOf(marks), sprites, picked, focused, move);
  const clear = { x: 0, y: 0, w: 160 * zoom, h: 160 * zoom };
  paintMap(canvas, scene, { ...camera, zoom }, clear, 1, {
    lag,
    lit: options.lit,
    dim: options.dim,
    past: options.past,
    suggested: options.suggested,
    points: options.points,
    draftArea: options.draftArea,
    cursor: options.cursor,
  });
  return (...names: string[]) => calls.filter(([name]) => names.includes(name));
}
const LEAD = "rgb(1, 2, 3)";

it("dims the map around what is followed, under everything of whoever is picked", () => {
  const [who, other] = [person(4, 4, { reach: { squares: 2, directions: ["right"] } }), door(8, 8)];
  const move = { ghost: { ...who }, to: { x: 2, y: 4 } };
  const picked = { ...who, x: 2 };
  const rect = { x: 24, y: 40, w: 80, h: 200 };
  const options = { marks: [picked, other], picked, move, focused: other };
  const calls = draw(2, { ...options, dim: { rect, by: 0.5 } });
  const all = calls("rect", "fill", "strokeRect", "stroke", "drawImage");
  const at = all.findIndex(([name, [rule]]) => name === "fill" && rule === "evenodd");
  // The map, less the part that is on it. Whatever is beside the map keeps its colour.
  expect(all.slice(at - 2, at).map(([name, args]) => [name, ...args])).toEqual([
    ["rect", 0, 0, 320, 320],
    ["rect", 48, 80, 160, 240],
  ]);
  expect(all[at]?.[2].fillStyle).toMatch(/^rgba\(12, 14, 18, 0\.\d+\)$/);
  // Before it the art and the door. After it the focus ring, the path and the pick.
  const after = all.slice(at + 1);
  expect(after.filter(([name]) => name === "strokeRect")).toHaveLength(4);
  expect(after.some(([, , style]) => style.strokeStyle === LEAD)).toBe(true);
  expect(all.slice(0, at).some(([, , style]) => style.strokeStyle === LEAD)).toBe(false);
  // None of it when it covers all of the map, or once it has faded.
  const dims = (dim: Options["dim"]) =>
    draw(2, { ...options, dim })("fill").filter(([, [rule]]) => rule === "evenodd").length;
  expect([dims(undefined), dims({ rect, by: 0 }), dims({ rect, by: 1 })]).toEqual([0, 0, 1]);
});

it("fades what is left of a change that is over, and fills only whoever was saved", () => {
  const [ghost, picked] = [person(2, 4), person(6, 4)];
  const move = { ghost, to: { x: 6, y: 4 } };
  const sprites = new Map([
    [ghost, size(16, 16)],
    [picked, size(16, 16)],
  ]);
  const paint = (past: Options["past"]) => draw(2, { marks: [picked], picked, sprites, past });
  const alphas = (calls: Call[]) => calls.map(([, , style]) => Number(style.globalAlpha ?? 1));
  const walks = paint({ move, fill: 0, left: 0.5 });
  // The art, the ghost and whoever is picked.
  expect(alphas(walks("drawImage"))).toEqual([1, 0.25, 1]);
  const lines = alphas(walks("stroke"));
  expect(lines.length).toBeGreaterThan(3);
  expect(lines.every((alpha) => alpha === 0.5)).toBe(true);
  expect(alphas(walks("strokeRect")).every((alpha) => alpha === 1)).toBe(true);
  expect(walks("createLinearGradient")).toEqual([]);
  // A person who was saved where they are has neither ghost nor path.
  const saved = paint({ fill: 0.4, left: 1 });
  expect([saved("stroke"), saved("createLinearGradient").length]).toEqual([[], 1]);
});

it("smooths the art and the sprites only below half a step", () => {
  const who = person(0, 0);
  const smooth = (zoom: number) =>
    draw(zoom, { marks: [who], sprites: new Map([[who, size(16, 16)]]) })("drawImage").map(
      ([, , style]) => style.imageSmoothingEnabled,
    );
  for (const zoom of [0.1, 0.49]) expect(smooth(zoom)).toEqual([true, true]);
  for (const zoom of [0.5, 0.75, 1, 6]) expect(smooth(zoom)).toEqual([false, false]);
});

it("still draws a marker for people on a very small map", () => {
  const radius = (zoom: number) => draw(zoom, { marks: [person(0, 0)] })("arc")[0]?.[1][2];
  expect(radius(0.05)).toBeGreaterThan(0);
  expect(radius(0.5)).toBeGreaterThan(2);
});

it("draws people as their sprites, standing on their square", () => {
  const [small, tall, odd] = [person(2, 3), person(4, 5), person(6, 1)];
  const sprites = new Map([
    [small, size(16, 16)],
    [tall, size(32, 48)],
    [odd, size(8, 24)],
  ]);
  const drawn = draw(2, { marks: [small, tall, odd], sprites });
  const at = new Map(drawn("drawImage").map(([, [image, ...where]]) => [image, where]));
  expect(at.get(sprites.get(small))).toEqual([64, 96, 32, 32]);
  // Twice as wide and three times as tall as its square: half a square out each side, and up.
  expect(at.get(sprites.get(tall))).toEqual([4 * 32 - 16, 6 * 32 - 96, 64, 96]);
  expect(at.get(sprites.get(odd))).toEqual([6 * 32 + 8, 2 * 32 - 48, 16, 48]);
  expect(drawn("arc", "strokeRect")).toEqual([]);
});

it("draws a plain marker when a sprite can't be read", () => {
  const [plain, seen] = [person(2, 3), person(4, 5)];
  const drawn = draw(2, { marks: [plain, seen], sprites: new Map([[seen, size(16, 16)]]) });
  expect(drawn("arc").map(([, args]) => args.slice(0, 2))).toEqual([[80, 112]]);
  expect(drawn("drawImage")).toHaveLength(2);
});

it("draws nearer people over those behind, and whoever is picked over everyone", () => {
  const marks = [person(0, 4), person(1, 2), person(2, 3)];
  const sprites = new Map(marks.map((mark) => [mark, size(16, 32)]));
  const order = (picked?: MapMark) =>
    draw(1, { marks, sprites, picked })("drawImage")
      .slice(1)
      .map(([, [image]]) => marks.findIndex((mark) => sprites.get(mark) === image));
  expect(order()).toEqual([1, 2, 0]);
  expect(order(marks[1])).toEqual([2, 0, 1]);
  // On one square, a click picks the first, so that is the one you see.
  marks.splice(0, 3, ...["a", "b"].map((id) => person(1, 1, { record: { schema_id: "p", id } })));
  for (const mark of marks) sprites.set(mark, size(16, 16));
  expect(order()).toEqual([1, 0]);
});

it("draws doors, signs and items over the people in front of them", () => {
  const [gate, near] = [door(3, 3), person(3, 4)];
  const drawn = draw(2, { marks: [gate, near], sprites: new Map([[near, size(16, 32)]]) });
  const order = drawn("drawImage", "strokeRect").map(([name]) => name);
  expect(order.lastIndexOf("drawImage")).toBeLessThan(order.indexOf("strokeRect"));
  expect(drawn("strokeRect").at(-1)?.[1]).toEqual([3 * 32 + 8, 3 * 32 + 8, 16, 16]);
});

it("rings whoever is picked in the project's colour, with a dark edge, around their sprite", () => {
  const who = person(3, 3);
  const options = { marks: [who, door(3, 3)], sprites: new Map([[who, size(16, 32)]]) };
  expect(draw(2, options)("strokeRect").some(([, , s]) => s.strokeStyle === LEAD)).toBe(false);
  const drawn = draw(2, { ...options, picked: who });
  const [edge, ring] = drawn("strokeRect").slice(-2);
  // Two pixels outside a sprite two squares tall, and painted before it.
  expect(ring?.[2]).toMatchObject({ strokeStyle: LEAD, lineWidth: 2 });
  expect(ring?.[1]).toEqual([94, 62, 36, 68]);
  expect(edge?.[1]).toEqual(ring?.[1]);
  expect(edge?.[2].lineWidth).toBeGreaterThan(2);
  const order = drawn("drawImage", "strokeRect", "fillRect", "arc").map(([name]) => name);
  expect(order.slice(-4)).toEqual(["fillRect", "strokeRect", "strokeRect", "drawImage"]);
});

it("says how many people share a square, as one hides the other", () => {
  const marks = [person(1, 1), person(1, 1, { record: { schema_id: "people", id: "b" } })];
  const said = (more: readonly MapMark[], zoom = 2) =>
    draw(zoom, { marks: [...marks, ...more] })("fillText").map(([, args]) => args[0]);
  expect(said([person(2, 2)])).toEqual(["2"]);
  expect(said([door(1, 1), person(1, 1, { record: { schema_id: "people", id: "c" } })])).toEqual([
    "3",
  ]);
  expect(said([], 0.5)).toEqual(["2"]);
  // There is no room to read it on a map smaller than that.
  expect(said([], 0.4)).toEqual([]);
});

it("puts the number beside the sprites and their rings, inside the stage", () => {
  const at = (x: number, y: number, zoom: number, ringed = {}) => {
    const marks = ["a", "b"].map((id) => person(x, y, { record: { schema_id: "p", id } }));
    const sprites = new Map(marks.map((mark) => [mark, size(16, 32)]));
    const [mark] = marks;
    const options = { marks, sprites, ...("pick" in ringed && { picked: mark }) };
    const drawn = draw(zoom, { ...options, ...("focus" in ringed && { focused: mark }) });
    // The last one, as the pick has a fill of its own.
    return drawn("fillRect").at(-1)?.[1];
  };
  for (const zoom of [0.5, 1, 3]) {
    const box = 16 * zoom;
    expect(at(4, 4, zoom)).toEqual([5 * box, 3 * box, 12, 12]);
    expect(at(4, 4, zoom, { pick: 1 })).toEqual([5 * box + 4, 3 * box - 4, 12, 12]);
    expect(at(4, 4, zoom, { pick: 1, focus: 1 })).toEqual([5 * box + 8, 3 * box - 8, 12, 12]);
    // On the other side at the right edge, and pushed down at the top.
    expect(at(9, 0, zoom)).toEqual([9 * box - 12, 0, 12, 12]);
  }
});

/** Two people on one square, others around them, and a stage of `size` that starts at `from`. */
const numbered = (zoom: number, others: readonly MapMark[], at = [4, 4], from = [0, 0]) => {
  const [x = 0, y = 0] = at;
  const crowd = ["a", "b"].map((id) => person(x, y, { record: { schema_id: "p", id } }));
  const marks = [...crowd, ...others];
  const people = marks.filter(({ kind }) => kind === "person");
  const sprites = new Map(people.map((mark) => [mark, size(16, 32)]));
  const [left = 0, top = 0] = from;
  return draw(zoom, { marks, sprites, camera: { cx: left + 80, cy: top + 80 } })("fillRect").map(
    ([, args]) => args,
  );
};

it("draws a number only while some of its people are in view", () => {
  // They are painted from 64,48 to 80,80 on the map, and 160 by 160 of it is in view.
  for (const away of [
    [0, 80],
    [80, 0],
    [-96, 0],
    [0, -112],
  ]) {
    expect(numbered(2, [], [4, 4], away)).toEqual([]);
    const nearly = away.map((by) => by - Math.sign(by));
    const [x = -1, y = -1] = (numbered(2, [], [4, 4], nearly)[0] ?? []) as number[];
    // All of the number is inside.
    expect([x >= 0, y >= 0, x <= 320 - 12, y <= 320 - 12]).toEqual([true, true, true, true]);
  }
});

it("keeps the number off those around them, while there is a free side", () => {
  const [right, left] = [person(5, 4), person(3, 4)];
  const [above, below] = [person(4, 2), person(4, 6)];
  for (const zoom of [0.5, 1]) {
    const box = 16 * zoom;
    const [across, up] = [4 * box, 3 * box];
    const at = (...others: MapMark[]) => numbered(zoom, others)[0]?.slice(0, 2);
    expect(at()).toEqual([across + box, up]);
    expect(at(right)).toEqual([across - 12, up]);
    expect(at(door(5, 3))).toEqual([across - 12, up]);
    expect(at(right, left)).toEqual([across + box / 2 - 6, up - 12]);
    expect(at(right, left, above)).toEqual([across + box / 2 - 6, up + 2 * box]);
    // Nowhere is free, so it stays where you expect it.
    expect(at(right, left, above, below)).toEqual([across + box, up]);
  }
});

it("draws a clear ring around what has focus, also at the edge of the map", () => {
  const marks = [person(0, 0), person(4, 4)];
  const ring = (focused: MapMark | undefined, picked?: MapMark) =>
    draw(2, { marks, focused, picked })("strokeRect").at(-1);
  expect(ring(undefined)).toBeUndefined();
  const [x, y, w, h] = ring(marks[1])?.[1] as number[];
  expect([x, y]).toEqual([4 * 32 - 6, 4 * 32 - 6]);
  expect([w, h]).toEqual([44, 44]);
  const [left, top] = ring(marks[0])?.[1] as number[];
  expect(Math.min(left ?? 0, top ?? 0)).toBeGreaterThan(0);
  // Larger than the pick's ring and in another colour, so each is seen beside the other.
  const both = draw(2, { marks, focused: marks[1], picked: marks[1] })("strokeRect").slice(-3);
  expect(both.map(([, , style]) => style.strokeStyle === LEAD)).toEqual([true, false, false]);
  expect(both[2]?.[1]).toEqual([x, y, w, h]);
});

const sees = (squares: number, ...directions: Direction[]) => ({ reach: { squares, directions } });

it("draws a line for each way someone looks", () => {
  const who = person(4, 4, sees(3, "up", "down", "left", "right"));
  // Each line has a bar where it ends.
  expect(draw(1, { marks: [who] })("moveTo")).toHaveLength(8);
  const right = draw(1, { marks: [person(4, 4, sees(3, "right"))] });
  const [from, to] = [right("moveTo")[0]?.[1], right("lineTo")[0]?.[1]] as number[][];
  expect(from).toEqual([5 * 16, 4.5 * 16]);
  expect(to?.[1]).toBe(4.5 * 16);
  expect(to?.[0]).toBeGreaterThan(7 * 16);
  expect(to?.[0]).toBeLessThan(8 * 16);
});

it("shows the end of a short line behind someone's own head, on both sides of it", () => {
  const ends = (squares: number, height: number) => {
    const who = person(4, 4, sees(squares, "up"));
    const drawn = draw(2, { marks: [who], sprites: new Map([[who, size(16, height)]]) });
    return [drawn("moveTo")[1]?.[1][0], drawn("lineTo")[1]?.[1][0]].map(Number);
  };
  // The sprite is painted from 128 to 160.
  const [from = 0, to = 0] = ends(1, 32);
  expect([Math.min(from, to), Math.max(from, to)]).toEqual([118, 170]);
  for (const [squares, height] of [
    [3, 32],
    [1, 16],
  ] as const) {
    const [a = 0, b = 0] = ends(squares, height);
    expect([Math.min(a, b), Math.max(a, b)]).toEqual([136, 152]);
  }
});

it("draws no line when sight isn't known", () => {
  expect(draw(1, { marks: [person(4, 4), door(1, 1)] })("moveTo", "lineTo")).toEqual([]);
  // Nor for someone who looks straight at the edge.
  expect(draw(1, { marks: [person(9, 4, sees(3, "right"))] })("moveTo", "lineTo")).toEqual([]);
});

it("draws the picked person's line stronger, and last", () => {
  const marks = [person(1, 1, sees(3, "right")), person(1, 3, sees(3, "right"))];
  const sprites = new Map(marks.map((mark) => [mark, size(16, 16)]));
  const widths = (picked?: MapMark) =>
    draw(1, { marks, sprites, picked })("stroke").map(([, , style]) => Number(style.lineWidth));
  const [plain = 0, mine = 0] = [widths().at(-1), widths(marks[0]).at(-1)];
  expect(mine).toBeGreaterThan(plain);
  const strokes = draw(1, { marks, sprites, picked: marks[0] })("stroke");
  // Dark and light for everyone else, then dark and the project's colour for the pick.
  expect(strokes.map(([, , style]) => style.strokeStyle === LEAD)).toEqual([
    false,
    false,
    false,
    true,
  ]);
  expect(strokes.map(([, , style]) => style.lineWidth)).toEqual([3, 1, 5, 3]);
});

/** Someone picked who went from 2, 6 to `to`, with a sprite of a square, now and as they were. */
function moved(to: Square, zoom = 1, more: Options = {}) {
  const [picked, ghost] = [person(to.x, to.y), person(2, 6)];
  const sprites = new Map([picked, ghost].map((mark) => [mark, size(16, 16)]));
  const drawn = draw(zoom, { marks: [picked], sprites, picked, move: { ghost, to }, ...more });
  return { drawn, picked, ghost, sprites };
}
const dots = (drawn: ReturnType<typeof draw>) => {
  const all = drawn("beginPath", "moveTo", "lineTo", "stroke", "setLineDash");
  const to = all.findIndex(([name, [dash]]) => name === "setLineDash" && `${dash}` !== "");
  const from = all.map(([name]) => name).lastIndexOf("beginPath", to);
  return all
    .slice(Math.max(0, from), Math.max(0, to))
    .filter(([name]) => name === "moveTo" || name === "lineTo");
};

it("draws the old place, the path and the new place", () => {
  const { drawn, picked, ghost, sprites } = moved({ x: 6, y: 3 });
  const [, old, now] = drawn("drawImage");
  // Faint, and under everyone. Whoever moved is as they were, somewhere else.
  expect(old?.[1]).toEqual([sprites.get(ghost), 32, 96, 16, 16]);
  expect(old?.[2].globalAlpha).toBeLessThan(0.7);
  expect(now?.[1]).toEqual([sprites.get(picked), 96, 48, 16, 16]);
  expect(now?.[2].globalAlpha).toBe(1);
  // Across, then up, from the edge of one square to the edge of the other.
  const [start, corner, end] = dots(drawn).map(([, args]) => args);
  expect(start).toEqual([48, 104]);
  expect(corner).toEqual([104, 104]);
  expect(end?.[0]).toBe(104);
  expect(Number(end?.[1])).toBeGreaterThanOrEqual(64);
  expect(Number(end?.[1])).toBeLessThan(80);
  // Nothing after it is dotted.
  expect(drawn("setLineDash").at(-1)?.[1]).toEqual([[]]);
  expect(drawn("strokeRect").at(-1)?.[2].lineCap).toBe("butt");
});

it("marks the new place while they aren't on it, and the old one while they aren't on that", () => {
  const boxes = (drawn: ReturnType<typeof draw>) =>
    drawn("strokeRect").filter(([, args]) => `${args}` === "96,48,16,16").length;
  const ghosts = (drawn: ReturnType<typeof draw>) =>
    drawn("drawImage").filter(([, , style]) => Number(style.globalAlpha) < 1).length;
  const to = { x: 6, y: 3 };
  const there = moved(to).drawn;
  expect([boxes(there), ghosts(there)]).toEqual([0, 1]);
  const halfway = moved(to, 1, { lag: { x: -2, y: 0 } }).drawn;
  expect([boxes(halfway), ghosts(halfway)]).toEqual([2, 1]);
  const back = moved(to, 1, { lag: { x: -4, y: 3 } }).drawn;
  expect([boxes(back), ghosts(back)]).toEqual([2, 0]);
  // The path leads there all the while.
  const path = (drawn: ReturnType<typeof draw>) => dots(drawn).map(([, args]) => args);
  expect(path(back)).toEqual(path(there));
});

it("keeps the old place under whoever stands there now", () => {
  const [picked, other, ghost] = [person(6, 3), person(2, 6), person(2, 6)];
  const sprites = new Map([picked, other, ghost].map((mark) => [mark, size(16, 16)]));
  const drawn = draw(1, { marks: [other, picked], sprites, picked, move: { ghost, to: picked } });
  const order = drawn("drawImage").slice(1);
  const names = order.map(([, [sprite]]) =>
    sprite === sprites.get(ghost) ? "ghost" : sprite === sprites.get(other) ? "other" : "picked",
  );
  expect(names).toEqual(["ghost", "other", "picked"]);
});

it("still draws the old place of someone without a sprite", () => {
  const { drawn } = moved({ x: 6, y: 3 }, 1, { sprites: new Map() });
  const [old] = drawn("arc");
  expect(old?.[1].slice(0, 2)).toEqual([40, 104]);
  expect(old?.[2].globalAlpha).toBeLessThan(0.7);
});

it.each([0.05, 0.5, 6])(
  "points at the new place, also right beside the old one, at %sx",
  (zoom) => {
    for (const to of [
      { x: 3, y: 6 },
      { x: 2, y: 5 },
      { x: 2, y: 7 },
      { x: 1, y: 6 },
    ]) {
      const { drawn } = moved(to, zoom);
      const tip = drawn("fill").length;
      expect(tip).toBeGreaterThan(0);
      // A leg without any length has no dots, and none go back.
      const path = dots(drawn).map(([, args]) => args.map(Number));
      const [from, end] = [path[0], path.at(-1)];
      if (!from || !end) throw new Error("no path");
      const along =
        ((end[0] ?? 0) - (from[0] ?? 0)) * (to.x - 2) +
        ((end[1] ?? 0) - (from[1] ?? 0)) * (to.y - 6);
      expect(along).toBeGreaterThanOrEqual(0);
    }
  },
);

it("keeps the point of the path above a head that would hide it", () => {
  const end = (height: number) => {
    const [picked, ghost] = [person(2, 8), person(2, 1)];
    const sprites = new Map([[picked, size(16, height)]]);
    const drawn = draw(1, { marks: [picked], sprites, picked, move: { ghost, to: picked } });
    return Number(dots(drawn).at(-1)?.[1][1]);
  };
  expect(end(16) - end(32)).toBe(16);
});

it("draws nothing extra for someone who hasn't moved", () => {
  const who = person(6, 3, sees(3, "right"));
  const drawn = draw(1, { marks: [who], picked: who, sprites: new Map([[who, size(16, 16)]]) });
  expect(drawn("drawImage")).toHaveLength(2);
  expect(drawn("setLineDash", "fill")).toEqual([]);
  // The ring of the pick, dark and then in colour.
  expect(drawn("strokeRect")).toHaveLength(2);
});

it("lights each part by its shape, not only its colour", () => {
  const picked = person(6, 3, sees(3, "right"));
  const move = { ghost: person(2, 6), to: picked };
  /** Everything stroked, as how wide and in which colour. */
  const lines = (...lit: Lit[]) =>
    draw(1, { marks: [picked], picked, move, lit })("stroke", "strokeRect").map(
      ([name, args, { lineWidth, strokeStyle }]) =>
        `${name} ${args} ${lineWidth} ${strokeStyle}`.replace(/ +/g, " "),
    );
  const plain = lines();
  for (const lit of ["sight", "place", "look"] as const) {
    const now = lines(lit);
    const added = now.filter((line) => !plain.includes(line));
    // A white core, and a wider line around it.
    expect([lit, added.some((line) => / white$/.test(line))]).toEqual([lit, true]);
    expect([lit, added.length > 1]).toEqual([lit, true]);
  }
  // The dots of the path are wider too.
  const dotted = (...lit: Lit[]) =>
    draw(1, { marks: [picked], picked, move, lit })("setLineDash", "stroke").findIndex(
      ([name, , { lineWidth, strokeStyle }]) =>
        name === "stroke" && lineWidth === 5 && `${strokeStyle}`.startsWith("rgba(255"),
    );
  expect([dotted() < 0, dotted("place") < 0]).toEqual([true, false]);
  // Only their own line of sight, and never without one.
  const other = person(1, 1, sees(3, "right"));
  const count = (lit: Lit[]) => draw(1, { marks: [other], picked: person(6, 3), lit })("stroke");
  expect(count(["sight"])).toHaveLength(count([]).length);
});

it("draws a picture onto its own canvas only once", () => {
  const put = vi.fn();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
    putImageData: put,
  } as unknown as null);
  const image = { width: 16, height: 32, data: new Uint8ClampedArray(2048) } as ImageData;
  const first = paintPicture(image);
  expect([first.width, first.height]).toEqual([16, 32]);
  expect(paintPicture(image)).toBe(first);
  expect(put).toHaveBeenCalledTimes(1);
});

it("makes the canvas as large as its space on any screen", () => {
  const canvas = document.createElement("canvas");
  vi.spyOn(canvas, "getContext").mockReturnValue(null);
  const scene = composeScene(ART, null, new Map(), undefined, undefined);
  paintMap(canvas, scene, { cx: 0, cy: 0, zoom: 4 }, { x: 0, y: 0, w: 321, h: 240 }, 1.5);
  expect([canvas.width, canvas.height]).toEqual([482, 360]);
  expect(Number.parseFloat(canvas.style.width) * 1.5).toBeCloseTo(482, 3);
});

it("hears every move to a screen of another density, until it is stopped", () => {
  const screens = new Map<string, EventTarget>();
  vi.stubGlobal("matchMedia", (query: string) => {
    const screen = screens.get(query) ?? new EventTarget();
    screens.set(query, screen);
    return screen;
  });
  const moveTo = (density: number) => {
    const from = screens.get(`(resolution: ${window.devicePixelRatio}dppx)`);
    vi.stubGlobal("devicePixelRatio", density);
    from?.dispatchEvent(new Event("change"));
  };
  const changed = vi.fn();
  const stop = watchDensity(changed);
  moveTo(2);
  moveTo(1.5);
  expect(changed).toHaveBeenCalledTimes(2);
  stop();
  moveTo(1);
  expect(changed).toHaveBeenCalledTimes(2);
  vi.unstubAllGlobals();
});

it("repaints for as long as the project's colour takes to change, until it is stopped", async () => {
  const themed = document.body.appendChild(document.createElement("div"));
  themed.dataset.theme = "dark";
  const canvas = themed.appendChild(document.createElement("canvas"));
  let flowing = 2;
  const getAnimations = () => (flowing-- > 0 ? [{}] : []);
  Object.assign(themed, { getAnimations });
  const frames: FrameRequestCallback[] = [];
  const cancel = vi.fn();
  vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => frames.push(run));
  vi.stubGlobal("cancelAnimationFrame", cancel);
  const repaint = vi.fn();
  const stop = watchColour(canvas, repaint);
  expect(repaint).not.toHaveBeenCalled();
  themed.dataset.scheme = "teal";
  await Promise.resolve();
  expect(repaint).toHaveBeenCalledTimes(1);
  frames.shift()?.(0);
  frames.shift()?.(0);
  expect(repaint).toHaveBeenCalledTimes(3);
  expect(frames).toHaveLength(0);
  flowing = 9;
  themed.dataset.theme = "light";
  await Promise.resolve();
  expect(repaint).toHaveBeenCalledTimes(4);
  stop();
  expect(cancel).toHaveBeenLastCalledWith(1);
  themed.dataset.theme = "dark";
  await Promise.resolve();
  expect(repaint).toHaveBeenCalledTimes(4);
  themed.remove();
  vi.unstubAllGlobals();
});

/** Someone a suggestion puts on another square. */
const suggest = (who: MapMark, x: number, y: number, more: Partial<Suggested> = {}): Suggested => ({
  from: { x: who.x, y: who.y },
  to: { x, y },
  mark: { ...who, x, y },
  sprite: size(16, 16),
  by: 1,
  isBright: true,
  nth: 0,
  ...more,
});
const isDashed = ([, , style]: Call) => ((style.dash as number[] | undefined)?.length ?? 0) > 0;

it("draws a suggestion clear and dashed, with a path to it whose point is empty", () => {
  const who = person(2, 4);
  const calls = draw(2, { marks: [who], suggested: [suggest(who, 6, 4)] });
  const boxes = calls("strokeRect").filter(isDashed);
  // Three pixels around the square, dark and then white.
  expect(boxes.map(([, args]) => args)).toEqual([
    [189, 125, 38, 38],
    [189, 125, 38, 38],
  ]);
  expect(boxes[1]?.[2].strokeStyle).toBe("white");
  // Never in the project's colour, and nothing is filled.
  const styles = calls("stroke", "strokeRect").map(([, , style]) => style.strokeStyle);
  expect(styles).not.toContain(LEAD);
  expect([calls("fillRect"), calls("fill").length]).toEqual([[], 1]);
  // The path ends before the box, whichever that is.
  const tip = (nth: number) => {
    const suggested = [suggest(who, 6, 4, { nth })];
    const lines = draw(2, { marks: [who], suggested })("moveTo", "lineTo");
    return Math.max(...lines.map(([, [x]]) => Number(x)));
  };
  expect([tip(0) < 189, tip(0) - tip(1)]).toEqual([true, 5]);
  const dots = calls("stroke").filter(isDashed);
  expect(dots.map(([, , style]) => (style.dash as number[])[0])).toEqual([0.1, 0.1]);
  // Your own path is filled at its point.
  const own = draw(2, { marks: [who], picked: who, move: { ghost: who, to: { x: 6, y: 4 } } });
  expect(own("fill").length).toBeGreaterThan(1);
});

it("draws a suggested look over someone only for the one pointed at", () => {
  const who = person(2, 4);
  const sprites = new Map([[who, size(16, 16)]]);
  const drawn = (more: Partial<Suggested>) =>
    draw(2, { marks: [who], sprites, suggested: [suggest(who, 2, 4, more)] })("drawImage").length;
  // The map, them, and what they would look like.
  expect([drawn({}), drawn({ isBright: false })]).toEqual([3, 2]);
  // It would look the same, so there is nothing to add.
  expect(drawn({ sprite: sprites.get(who) })).toBe(2);
  // No path either, as they stay.
  expect(draw(2, { marks: [who], suggested: [suggest(who, 2, 4)] })("lineTo")).toEqual([]);
});

it("keeps suggestions around every other box and apart from each other", () => {
  const [who, other] = [person(2, 4), person(6, 4)];
  const reach = (options: Options, nth = 0) => {
    const suggested = [suggest(who, 6, 4, { nth })];
    const boxes = draw(2, { marks: [who, other], suggested, ...options })("strokeRect");
    return 192 - Number(boxes.filter(isDashed)[0]?.[1][0]);
  };
  const free = reach({});
  const [picked, focused] = [reach({ picked: other }), reach({ focused: other })];
  expect([picked > free + 2, focused > picked + 2, reach({}, 1) > free + 3]).toEqual([
    true,
    true,
    true,
  ]);
  // Also around the ghost of someone you moved yourself.
  const moved = { ...other, x: 1 };
  const move = { ghost: other, to: { x: 1, y: 4 } };
  expect(reach({ marks: [who, moved], picked: moved, move })).toBe(picked);
});

it("draws no third box around a square, unless it is of the one pointed at", () => {
  const who = person(2, 4);
  const boxes = (isBright: boolean, to: Suggested["to"] = { x: 6, y: 4 }) => {
    const suggested = [suggest(who, 6, 4, { nth: 2, isBright, to })];
    const calls = draw(2, { marks: [who], suggested });
    return [calls("strokeRect").filter(isDashed).length, calls("lineTo").length > 0];
  };
  // Its path stays, as it comes from someone else.
  expect([boxes(false), boxes(true)]).toEqual([
    [0, true],
    [2, true],
  ]);
  expect(boxes(false, null)).toEqual([0, false]);
});

it("draws what a suggestion does to whoever is picked over them", () => {
  const who = person(2, 4);
  const [own, other] = [size(16, 16), size(16, 16)];
  const calls = (each: Suggested) =>
    draw(2, { marks: [who], picked: who, sprites: new Map([[who, own]]), suggested: [each] });
  const looks = calls(suggest(who, 2, 4, { sprite: other }))("drawImage").map(([, [art]]) => art);
  expect([looks.at(-2) === own, looks.at(-1) === other]).toEqual([true, true]);
  // Struck out over them too, also while nothing is pointed at.
  for (const isBright of [true, false]) {
    const all = calls(suggest(who, 2, 4, { to: null, isBright }))("drawImage", "lineTo");
    expect(all.at(-1)?.[0]).toBe("lineTo");
  }
});

it("draws a faint path and ghost once, however many suggest the same", () => {
  const [who, other] = [person(2, 4), person(1, 1)];
  const marks = [who, other];
  const drawn = (more: readonly Suggested[]) => {
    const calls = draw(2, { marks, suggested: more });
    return [calls("drawImage").length, calls("stroke").filter(isDashed).length];
  };
  const faint = (nth: number, from = who) => suggest(from, 6, 4, { nth, isBright: false });
  const one = drawn([faint(0)]);
  expect(drawn([faint(0), faint(1), faint(2)])).toEqual(one);
  // The one pointed at is drawn over it, and someone else has a path of their own.
  const [images = 0, strokes = 0] = one;
  const twice = [images + 1, strokes * 2];
  expect(drawn([faint(0), suggest(who, 6, 4, { nth: 1 })])).toEqual(twice);
  expect(drawn([faint(0), faint(1, other)])).toEqual(twice);
});

it("dims the faint ones with the map, and keeps the one pointed at in the light", () => {
  const who = person(2, 4);
  const dim = { rect: { x: 0, y: 0, w: 16, h: 16 }, by: 1 };
  const order = (isBright: boolean) => {
    const suggested = [suggest(who, 6, 4, { isBright, by: isBright ? 1 : 0.45 })];
    const all = draw(2, { marks: [who], suggested, dim })("fill", "strokeRect");
    const veil = all.findIndex(([, [rule]]) => rule === "evenodd");
    return all.findIndex(isDashed) > veil;
  };
  expect([order(false), order(true)]).toEqual([false, true]);
  const faint = draw(2, { marks: [who], suggested: [suggest(who, 6, 4, { by: 0.45 })] });
  const [box] = faint("strokeRect").filter(isDashed);
  expect(box?.[2].globalAlpha).toBe(0.45);
});

it("strikes out someone it takes away, and draws no path from another map", () => {
  const who = person(2, 4);
  const away = suggest(who, 2, 4, { to: null });
  const lines = draw(2, { marks: [who], suggested: [away] })("moveTo", "lineTo");
  expect(lines.map(([name, args]) => [name, ...args])).toEqual([
    ["moveTo", 61, 163],
    ["lineTo", 99, 125],
  ]);
  const come = draw(2, { marks: [], suggested: [suggest(who, 6, 4, { from: null })] });
  expect([come("lineTo"), come("strokeRect").length, come("drawImage").length]).toEqual([[], 2, 2]);
});

/** The number and the middle of the disc of each point, with a tip that says where it points. */
function pointsOf(points: readonly PaintedPoint[], options: Options = {}, zoom = 2) {
  const calls = draw(zoom, { ...options, points });
  const tips = calls("lineTo").map(([, [x, y]]) => [x, y]);
  const all = calls("fillText").map(([, [text, x, y]]) => ({
    text,
    x: Number(x),
    y: Number(y),
  }));
  return { all, tips };
}
const onSquare = (n: number, x: number, y: number, more: Partial<PaintedPoint> = {}) => ({
  n,
  rect: { x: x * 16, y: y * 16, w: 16, h: 16 },
  isSomeone: false,
  nth: 0,
  of: 1,
  ...more,
});

it("points at the middle of a square, and at someone from over their head", () => {
  const ground = pointsOf([onSquare(1, 4, 4)]);
  expect(ground.tips).toContainEqual([144, 144]);
  expect(ground.all).toEqual([{ text: "1", x: 144, y: expect.any(Number) }]);
  expect(ground.all[0]?.y).toBeLessThan(130);
  const { all, tips } = pointsOf([onSquare(2, 4, 4, { isSomeone: true })]);
  // 128 is where they begin.
  expect(all[0]?.y).toBeLessThan(118);
  expect(tips.every(([, y]) => Number(y) < 128)).toBe(true);
});

it("keeps a point whole at every edge, and leaves out one that is out of view", () => {
  for (const [x, y] of [
    [0, 0],
    [9, 0],
    [0, 9],
    [9, 9],
  ] as const)
    for (const isSomeone of [true, false]) {
      const [point] = pointsOf([onSquare(3, x, y, { isSomeone })]).all;
      for (const at of [point?.x, point?.y]) {
        expect(at).toBeGreaterThanOrEqual(11);
        expect(at).toBeLessThanOrEqual(309);
      }
      // Never on their face.
      const from = y * 32;
      if (isSomeone) expect(point?.y).not.toBeCloseTo(from + 16, -1);
    }
  expect(pointsOf([onSquare(3, 12, 4), onSquare(4, -2, 4)]).all).toEqual([]);
});

it("puts two on one square side by side, over whatever is suggested there", () => {
  const two = [0, 1].map((nth) => onSquare(nth + 1, 4, 4, { nth, of: 2 }));
  const [a, b] = pointsOf(two, {}, 0.5).all;
  expect(Number(b?.x) - Number(a?.x)).toBeGreaterThanOrEqual(20);
  const mark = person(4, 4);
  const [from, to] = [
    { x: 4, y: 4 },
    { x: 4, y: 4 },
  ];
  const outline = { from, to, mark, sprite: undefined, by: 1, isBright: true, nth: 0 };
  const calls = draw(2, { marks: [mark], suggested: [outline], points: two })(
    "strokeRect",
    "fillText",
  );
  expect(calls.slice(-2).map(([name]) => name)).toEqual(["fillText", "fillText"]);
});

it("draws area points with a dashed frame, live draft areas, keyboard cursor, and lit halos", () => {
  const area = {
    n: 3,
    rect: { x: 3 * 16, y: 4 * 16, w: 3 * 16, h: 2 * 16 },
    isSomeone: false,
    isArea: true,
    nth: 0,
    of: 1,
  };
  const plain = draw(2, { points: [area] });
  expect(plain("strokeRect").filter(isDashed)).toHaveLength(2);
  expect(plain("fillText").map(([, [text]]) => text)).toEqual(["3"]);
  // Lit area draws a wider dashed stroke plus an extra halo arc around the badge.
  const lit = draw(2, { points: [{ ...area, isLit: true }] });
  const plainWidth = Number(plain("strokeRect").filter(isDashed).at(-1)?.[2].lineWidth);
  const litWidth = Number(lit("strokeRect").filter(isDashed).at(-1)?.[2].lineWidth);
  expect(litWidth).toBeGreaterThan(plainWidth);
  expect(lit("arc").length).toBeGreaterThan(plain("arc").length);
  // Live draft area and keyboard cursor both draw cleanly.
  const preview = draw(2, {
    draftArea: { x: 16, y: 16, w: 32, h: 32 },
    cursor: { x: 2, y: 2 },
  });
  expect(preview("strokeRect").filter(isDashed)).toHaveLength(2);
  expect(preview("moveTo")).toHaveLength(2);
});
