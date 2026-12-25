// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import type { Direction } from "../outcome/model";
import type { MapLook, MapMark } from "./look";
import { composeScene, paintMap, paintPicture, watchColour, watchDensity } from "./paint";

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
}
type Call = readonly [what: string, args: readonly unknown[], style: Record<string, unknown>];

/** Every drawing call at a zoom, with the map's corner at the canvas's own. */
function draw(zoom: number, { marks = [], sprites = new Map(), picked, focused }: Options = {}) {
  const calls: Call[] = [];
  const style: Record<string, unknown> = { imageSmoothingEnabled: true };
  const context = new Proxy(style, {
    get: (known, name: string) =>
      name in known
        ? known[name]
        : (...args: unknown[]) => void calls.push([name, args, { ...known }]),
  });
  const canvas = document.createElement("canvas");
  canvas.style.color = "rgb(1, 2, 3)";
  vi.spyOn(canvas, "getContext").mockReturnValue(context as unknown as null);
  const scene = composeScene(ART, lookOf(marks), sprites, picked, focused);
  const clear = { x: 0, y: 0, w: 160 * zoom, h: 160 * zoom };
  paintMap(canvas, scene, { cx: 80, cy: 80, zoom }, clear, 1);
  return (...names: string[]) => calls.filter(([name]) => names.includes(name));
}
const LEAD = "rgb(1, 2, 3)";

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

it("rings whoever is picked in the project's colour, with a dark edge, over their sprite", () => {
  const who = person(3, 3);
  const options = { marks: [who, door(3, 3)], sprites: new Map([[who, size(16, 32)]]) };
  expect(draw(2, options)("strokeRect").some(([, , s]) => s.strokeStyle === LEAD)).toBe(false);
  const drawn = draw(2, { ...options, picked: who });
  const [edge, ring] = drawn("strokeRect").slice(-2);
  expect(ring?.[2]).toMatchObject({ strokeStyle: LEAD, lineWidth: 2 });
  expect(ring?.[1]).toEqual([97, 97, 30, 30]);
  expect(edge?.[1]).toEqual(ring?.[1]);
  expect(edge?.[2].lineWidth).toBeGreaterThan(2);
  expect(drawn("drawImage", "strokeRect").at(-1)?.[0]).toBe("strokeRect");
});

it("says how many people share a square, as one hides the other", () => {
  const marks = [person(1, 1), person(1, 1, { record: { schema_id: "people", id: "b" } })];
  const said = (more: readonly MapMark[], zoom = 2) =>
    draw(zoom, { marks: [...marks, ...more] })("fillText").map(([, args]) => args[0]);
  expect(said([person(2, 2)])).toEqual(["2"]);
  expect(said([door(1, 1), person(1, 1, { record: { schema_id: "people", id: "c" } })])).toEqual([
    "3",
  ]);
  // There is no room to read it on a small square.
  expect(said([], 0.5)).toEqual([]);
});

it("draws a clear ring around what has focus, also at the edge of the map", () => {
  const marks = [person(0, 0), person(4, 4)];
  const ring = (focused: MapMark | undefined, picked?: MapMark) =>
    draw(2, { marks, focused, picked })("strokeRect").at(-1);
  expect(ring(undefined)).toBeUndefined();
  const [x, y, w, h] = ring(marks[1])?.[1] as number[];
  expect([x, y]).toEqual([4 * 32 - 3, 4 * 32 - 3]);
  expect([w, h]).toEqual([38, 38]);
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
  expect(strokes.at(-1)?.[2].strokeStyle).toBe(LEAD);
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
