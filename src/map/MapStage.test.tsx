// @vitest-environment jsdom
import { act, cleanup, createEvent, fireEvent, render, screen } from "@testing-library/react";
import { type ReactNode, type RefObject, createRef } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { stubMotion } from "../testing/fakeMotion";
import { pictureClient, pictureReply } from "../testing/fakePictures";
import { stubStageSize } from "../testing/fakeStage";
import { type MapSpace, MapStage, type MapStageHandle } from "./MapStage";
import type { Camera, Rect } from "./camera";
import { type MapLook, type MapMark, type Square, markKey } from "./look";
import { type MapStore, createMapStore } from "./mapStore";
import type { Place, Sides } from "./place";
import type { MapSuggestion } from "./useMapSuggestions";

const mark = (id: string, x: number, y = x): MapMark => ({
  kind: "person",
  name: `Person ${id}`,
  x,
  y,
  record: { schema_id: "people", id },
  leads_to: null,
  note: null,
});
const MARKS = [mark("1", 0), mark("2", 1)];
const lookOf = (across: number, down: number, marks: readonly MapMark[]): MapLook => ({
  map: { schema_id: "maps", id: "deck" },
  name: "Deck",
  width: across,
  height: down,
  rows: Array(down).fill(".".repeat(across)),
  marks,
});
const art = (across: number, down: number) => ({
  widthPx: across * 16,
  heightPx: down * 16,
  pixels: new Uint8ClampedArray(across * down * 16 * 16 * 4),
});

interface Copy {
  readonly from: HTMLCanvasElement;
  readonly x: number;
  readonly y: number;
  readonly w: number;
  readonly h: number;
}
/** Every copy of the art onto the stage: where, and how large. `copies` has the sprites. */
let drawn: Omit<Copy, "from">[] = [];
let painted = 0;
let copies: Copy[] = [];
let moved: [number, number] = [0, 0];
let frames = 0;
let rings = 0;
/** How strong each dimming of the map was, and around what. */
let dims: { by: number; rect: number[] }[] = [];
let parts: number[][] = [];
/** The arrow to what the agent means, in the last frame. */
let arrow: { x: number; y: number; angle: number } | null = null;
/** The ring around what the agent read, in the last frame: its middle, its half width and height. */
let ringed: { x: number; y: number; w: number; h: number; by: number } | null = null;
/** Every dashed box in the last frame, which is what a suggestion is: its middle and how strong. */
let dashed: { x: number; y: number; by: number }[] = [];
/** How wide each of those is. */
let boxed: number[] = [];
/** How far each Fill was across whoever was saved, from 0 to 1, how strong, and its colour. */
let fills: { reach: number; by: number; colour: string }[] = [];
let waiting = new Map<number, FrameRequestCallback>();
let resize: (() => void)[] = [];
let now = 0;

/** Runs the next frame, if one was asked for. */
const frame = () =>
  act(() => {
    const due = [...waiting.values()];
    waiting = new Map();
    now += 1000 / 60;
    for (const run of due) run(now);
  });
function settle() {
  let frames = 0;
  while (waiting.size > 0 && frames < 600) {
    frame();
    frames++;
  }
  return frames;
}

beforeEach(() => {
  [drawn, painted, waiting, resize, now] = [[], 0, new Map(), [], 0];
  [copies, frames, rings] = [[], 0, 0];
  let dash: number[] = [];
  dashed = [];
  [dims, parts, fills, arrow, ringed] = [[], [], [], null, null];
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  stubStageSize(320, 240);
  let id = 0;
  vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => {
    waiting.set(++id, run);
    return id;
  });
  vi.stubGlobal("cancelAnimationFrame", (asked: number) => waiting.delete(asked));
  vi.stubGlobal(
    "ImageData",
    class {
      constructor(
        readonly data: Uint8ClampedArray,
        readonly width: number,
        readonly height: number,
      ) {}
    },
  );
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(readonly tell: () => void) {}
      observe(el: Element) {
        if (el.classList.contains("crt-map-stage")) resize.push(this.tell);
      }
      disconnect() {
        resize = resize.filter((tell) => tell !== this.tell);
      }
    },
  );
  const drawing = {
    putImageData: () => painted++,
    setTransform: () => {
      moved = [0, 0];
    },
    translate: (x: number, y: number) => {
      moved = [x, y];
    },
    setLineDash: (next: number[]) => {
      dash = next;
    },
    strokeStyle: "",
    strokeRect: (x: number, y: number, w: number, h: number) => {
      rings++;
      // Each is stroked twice, dark and then light.
      if (dash.length === 0 || drawing.strokeStyle !== "white") return;
      dashed.push({ x: x + w / 2, y: y + h / 2, by: drawing.globalAlpha });
      boxed.push(w);
    },
    fillStyle: "" as string | { reach: number; colour: string },
    alpha: 1,
    get globalAlpha() {
      return drawing.alpha;
    },
    // A browser keeps the last one when it is given one that can't be.
    set globalAlpha(asked: number) {
      if (asked >= 0 && asked <= 1) drawing.alpha = asked;
    },
    createLinearGradient: () => {
      const gradient = {
        reach: 0,
        colour: "",
        addColorStop: (at: number, colour: string) =>
          Object.assign(gradient, { reach: at }, colour !== "transparent" && { colour }),
      };
      return gradient;
    },
    fillRect: () => {
      if (typeof drawing.fillStyle === "object")
        fills.push({ ...drawing.fillStyle, by: drawing.globalAlpha });
    },
    beginPath: () => {
      parts = [];
    },
    rect: (...rect: number[]) => parts.push(rect),
    fill: (rule?: string) => {
      const by = Number(/([\d.]+)\)$/.exec(`${drawing.fillStyle}`)?.[1]);
      if (rule === "evenodd") dims.push({ by, rect: (parts[1] ?? []).map(Math.round) });
    },
    rotate: (angle: number) => {
      arrow = { x: moved[0], y: moved[1], angle: Math.round((angle * 180) / Math.PI) };
    },
    ellipse: (x: number, y: number, w: number, h: number) => {
      ringed = { x, y, w, h, by: drawing.globalAlpha };
    },
    drawImage: (from: HTMLCanvasElement, x: number, y: number, w: number, h: number) => {
      // No sprite in here is as wide as a map.
      if (from.width <= 16) return copies.push({ from, x: x + moved[0], y: y + moved[1], w, h });
      frames++;
      [arrow, ringed] = [null, null];
      [copies, dashed, boxed] = [[], [], []];
      return drawn.push({ x, y, w, h });
    },
  };
  // Any other drawing call does nothing.
  const context = new Proxy(drawing as object, {
    get: (known, name) => Reflect.get(known, name) ?? (() => {}),
  });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(context as unknown as null);
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  document.documentElement.removeAttribute("data-motion");
});

interface Options {
  readonly store?: MapStore;
  readonly size?: readonly [number, number];
  readonly marks?: readonly MapMark[];
  readonly pickedKey?: string | null;
  readonly client?: StudioClient;
  readonly look?: null;
  /** Whether someone who is dragged is picked, and whether they can be moved at all. */
  readonly picks?: boolean;
  readonly canMove?: (mark: MapMark) => boolean;
  readonly space?: RefObject<MapSpace | null>;
}
const NO_PICTURES = {} as StudioClient;
/** A 40 by 30 map at first: 640 by 480 of its own pixels, which just fits at 0.5x. */
function open({
  store,
  size = [40, 30],
  marks = MARKS,
  pickedKey = null,
  client = NO_PICTURES,
  look,
  picks = false,
  canMove = () => false,
  space,
}: Options = {}) {
  const held = store ?? createMapStore();
  if (!store) held.dispatch({ type: "openMap", mapId: "deck" });
  const onSquare = vi.fn();
  /** Picks at once, as it does with nothing to ask about. */
  const onPick = vi.fn((mark: MapMark | null) => {
    if (mark && picks) held.dispatch({ type: "pick", pick: { mapId: "deck", key: markKey(mark) } });
  });
  const ref: RefObject<MapStageHandle | null> = createRef();
  const image = art(...size);
  interface Shown {
    readonly pickedKey?: string | null;
    readonly image?: typeof image;
    readonly look?: MapLook | null;
    readonly unread?: boolean;
    readonly rev?: number;
    readonly sides?: Sides;
    readonly showing?: "now" | "after";
    readonly read?: { readonly key: string; readonly square: Square | null } | null;
    readonly note?: ReactNode;
    readonly suggested?: readonly MapSuggestion[];
  }
  const first = lookOf(...size, marks);
  const view = ({ rev = 1, ...props }: Shown = {}) => (
    <MapStage
      ref={ref}
      mapId="deck"
      name="Deck"
      image={image}
      look={first}
      source={{ client, projectId: "p1", rev }}
      pickedKey={pickedKey}
      store={held}
      onPick={onPick}
      onSquare={onSquare}
      canMove={canMove}
      space={space}
      {...props}
    />
  );
  const { rerender, unmount } = render(view(look === null ? { look } : {}));
  const canvas = screen.getByLabelText<HTMLCanvasElement>(/^Map of Deck/);
  const wheel = (init: WheelEventInit) => {
    const event = createEvent.wheel(canvas, { cancelable: true, ...init });
    // jsdom drops these two from a wheel event.
    for (const key of ["clientX", "clientY", "ctrlKey"] as const)
      Object.defineProperty(event, key, { value: init[key] ?? 0 });
    fireEvent(canvas, event);
    return event;
  };
  return {
    store: held,
    onPick,
    onSquare,
    canvas,
    wheel,
    unmount,
    stage: () => ref.current as MapStageHandle,
    /** Presses a zoom button until the zoom changed by this much. */
    zoom: (by: number) => {
      for (let i = 0; i < Math.abs(by) * 2; i++) ref.current?.zoom(by > 0 ? 1 : -1);
    },
    show: (props: Parameters<typeof view>[0]) => rerender(view(props)),
    rest: () => held.getSnapshot().camera,
  };
}
const at = () => drawn.at(-1) ?? { x: 0, y: 0, w: 0, h: 0 };
/** The hand is gone, so the camera goes to rest. */
const letGo = () => {
  act(() => vi.advanceTimersByTime(200));
  return settle();
};

const ALL = { x: 0, y: 0, w: 320, h: 240 };
const filled = (clear: Rect, covered: readonly Rect[] = []): MapSpace => ({
  full: true,
  clear: [clear],
  covered,
});

describe("Moving the map", () => {
  it("starts at the whole map, and paints the art only once", () => {
    const { rest, show, zoom } = open({ size: [8, 6] });
    expect(rest()).toEqual({ cx: 64, cy: 48, zoom: 2 });
    expect(at()).toEqual({ x: 32, y: 24, w: 256, h: 192 });
    zoom(1);
    expect(settle()).toBeGreaterThan(10);
    expect(drawn.length).toBeGreaterThan(10);
    show({ pickedKey: "people#1" });
    settle();
    expect(painted).toBe(1);
  });

  it("shows the whole map in what is clear, on a canvas that goes on under the rest", () => {
    const space = { current: filled({ x: 100, y: 20, w: 200, h: 200 }) };
    const { canvas, onSquare } = open({ size: [8, 6], space });
    settle();
    // 128 by 96 of its own pixels at 1x, in the middle of that.
    expect(at()).toEqual({ x: 136, y: 72, w: 128, h: 96 });
    expect([canvas.style.width, canvas.style.height]).toEqual(["320px", "240px"]);
    fireEvent.click(canvas, { clientX: 136 + 17, clientY: 72 + 1 });
    expect(onSquare).toHaveBeenCalledWith(1, 0, expect.anything());
  });

  it("shows the whole map in the part that suits its shape", () => {
    // One wide and low, one narrow and high, which is the larger.
    const clear = [
      { x: 0, y: 0, w: 320, h: 60 },
      { x: 200, y: 0, w: 120, h: 240 },
    ];
    const space = { current: { full: true, clear, covered: [] } };
    const middles = (
      [
        [40, 6],
        [6, 40],
        [2, 2],
      ] as const
    ).map((size) => {
      open({ size: [...size], space });
      settle();
      const { x, y, w, h } = at();
      cleanup();
      return [x + w / 2, y + h / 2];
    });
    expect(middles).toEqual([
      [160, 30],
      [260, 120],
      [260, 120],
    ]);
  });

  it("shows the whole map in the larger of two parts that show it equally large", () => {
    const small = { x: 0, y: 0, w: 120, h: 120 };
    const large = { x: 120, y: 0, w: 200, h: 120 };
    for (const clear of [
      [small, large],
      [large, small],
    ]) {
      open({ size: [6, 6], space: { current: { full: true, clear, covered: [] } } });
      settle();
      const { x, y, w, h } = at();
      expect([w, x + w / 2, y + h / 2]).toEqual([96, 220, 60]);
      cleanup();
    }
  });

  it("goes on from what is seen when what floats on it changes place or size", () => {
    stubStageSize(640, 480);
    const space: { current: MapSpace } = { current: filled({ x: 340, y: 0, w: 300, h: 480 }) };
    const { zoom, rest, stage } = open({ space });
    zoom(1.5);
    settle();
    const [before, corner] = [rest(), at()];
    space.current = filled({ x: 0, y: 0, w: 640, h: 200 });
    act(() => stage().measure());
    frame();
    expect(Math.hypot(at().x - corner.x, at().y - corner.y)).toBeLessThan(20);
    settle();
    expect(rest()).toEqual(before);
    expect(Math.hypot(at().x - corner.x, at().y - corner.y)).toBeGreaterThan(150);
  });

  it("keeps up with its panel at once, also when the list moves beside or below the map", () => {
    stubStageSize(400, 700);
    const docked = (w: number, h: number, isBeside: boolean): MapSpace => ({
      full: false,
      isBeside,
      clear: [{ x: 0, y: 0, w, h }],
      covered: [],
    });
    const space = { current: docked(400, 700, true) };
    const { stage } = open({ size: [30, 30], space });
    settle();
    const go = (next: MapSpace) => {
      space.current = next;
      act(() => stage().measure());
      frame();
      const first = at();
      const frames = settle();
      return { off: Math.abs(first.y - at().y), frames };
    };
    expect(go(docked(400, 300, false))).toEqual({ off: 0, frames: 0 });
    // The panel goes on changing its size after that. Only another zoom takes its time.
    expect(go(docked(360, 420, false)).off).toBe(0);
    space.current = docked(500, 500, false);
    act(() => stage().measure());
    frame();
    expect(at().w).toBeGreaterThan(240);
    expect(at().w).toBeLessThan(400);
    expect([at().x + at().w / 2, at().y + at().h / 2]).toEqual([
      expect.closeTo(250, 6),
      expect.closeTo(250, 6),
    ]);
    settle();
    expect(at().w).toBe(480);
    expect(go(docked(400, 700, true))).toEqual({ off: 0, frames: 0 });
    // Out of a filled window it goes on from what was seen, wherever the list is by then.
    go({ ...filled({ x: 0, y: 0, w: 400, h: 700 }), isBeside: true });
    expect(go(docked(400, 300, false)).off).toBeGreaterThan(40);
  });

  it("goes on from what is seen as the window fills, and back to the same view", () => {
    const space: { current: MapSpace } = { current: { full: false, clear: [ALL], covered: [] } };
    const { wheel, zoom, rest, stage } = open({ space });
    zoom(1.5);
    settle();
    wheel({ deltaX: 90, deltaY: -40 });
    letGo();
    const [before, corner] = [rest(), at()];
    const turn = (next: MapSpace) => {
      space.current = next;
      act(() => stage().measure());
    };
    // To the right of a chat, on a canvas four times as large.
    stubStageSize(640, 480);
    turn(filled({ x: 200, y: 0, w: 440, h: 480 }));
    let last = corner;
    const step = () => {
      frame();
      const moved = Math.hypot(at().x - last.x, at().y - last.y);
      last = at();
      return moved;
    };
    const steps = [0, 1, 2, 3, 4, 5, 6, 7].map(step);
    expect(steps[0]).toBeLessThan(Math.max(...steps) / 2);
    expect(Math.max(...steps)).toBeGreaterThan(10);
    // Halfway back, it slows down before it turns.
    turn({ full: false, clear: [ALL], covered: [] });
    const [first = 0, ...others] = [0, 1, 2, 3, 4, 5].map(step);
    expect(first).toBeLessThan((steps.at(-1) ?? 0) * 1.5);
    expect(others[1]).toBeLessThan(first);
    settle();
    expect([rest(), at()]).toEqual([before, corner]);
    turn(filled({ x: 200, y: 0, w: 440, h: 480 }));
    settle();
    expect(rest()).toMatchObject({ cx: before?.cx, zoom: before?.zoom });
    turn({ full: false, clear: [ALL], covered: [] });
    // The canvas is the last to change, and nothing on it does.
    settle();
    stubStageSize(320, 240);
    act(() => stage().measure());
    expect(waiting.size).toBe(0);
    expect([rest(), at()]).toEqual([before, corner]);
  });

  it("goes back to where it was when the filled window had room to spare", () => {
    const space: { current: MapSpace } = { current: { full: false, clear: [ALL], covered: [] } };
    const { wheel, zoom, rest, stage } = open({ space });
    zoom(1.5);
    settle();
    wheel({ deltaX: 90, deltaY: -40 });
    letGo();
    const before = rest();
    // All of the map fits, so it is in the middle there.
    stubStageSize(1600, 1200);
    space.current = filled({ x: 0, y: 0, w: 1600, h: 1200 });
    act(() => stage().measure());
    settle();
    expect(rest()).not.toEqual(before);
    space.current = { full: false, clear: [ALL], covered: [] };
    act(() => stage().measure());
    settle();
    expect(rest()).toEqual(before);
  });

  it("stays where you moved it in a filled window", () => {
    const space: { current: MapSpace } = { current: { full: false, clear: [ALL], covered: [] } };
    const { wheel, zoom, rest, stage } = open({ space });
    zoom(1.5);
    settle();
    const before = rest();
    space.current = filled({ x: 100, y: 0, w: 220, h: 240 });
    act(() => stage().measure());
    settle();
    wheel({ deltaX: 64, deltaY: 32 });
    letGo();
    const moved = rest();
    space.current = { full: false, clear: [ALL], covered: [] };
    act(() => stage().measure());
    settle();
    expect(rest()).toEqual(moved);
    expect(rest()).not.toEqual(before);
  });

  it("stops asking for frames once everything has settled", () => {
    const { wheel, unmount, zoom } = open();
    settle();
    expect(waiting.size).toBe(0);
    zoom(0.5);
    expect(waiting.size).toBe(1);
    expect(settle()).toBeLessThan(200);
    wheel({ deltaX: 40 });
    expect(waiting.size).toBe(1);
    letGo();
    expect(waiting.size).toBe(0);
    zoom(0.5);
    wheel({ deltaX: 40 });
    unmount();
    expect(waiting.size).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("comes to rest on whole pixels, and never steps back once it seems still", () => {
    // A quarter of this width leaves the map's corner halfway between two pixels.
    stubStageSize(322, 240);
    const { zoom, canvas } = open();
    zoom(0.5);
    settle();
    for (const [key, way] of [["ArrowRight", 1] as const, ["ArrowLeft", -1] as const]) {
      const from = drawn.length;
      fireEvent.keyDown(canvas, { key, shiftKey: true });
      settle();
      const seen = drawn.slice(from).map(({ x }) => x);
      const steps = seen.slice(1).map((x, i) => Math.sign(x - (seen[i] ?? x)));
      expect(new Set(steps.filter((step) => step !== 0))).toEqual(new Set([-way]));
      // Its last step is while it can still be seen to move.
      const last = steps.map(Math.abs).lastIndexOf(1);
      expect(steps.length - last).toBeGreaterThan(10);
    }
  });

  it("jumps to the end with reduced motion, also when it is turned on halfway", () => {
    const { zoom } = open({ size: [8, 6] });
    zoom(1);
    frame();
    expect(at().w).toBeLessThan(384);
    document.documentElement.dataset.motion = "reduced";
    frame();
    expect(at().w).toBe(384);
    expect(waiting.size).toBe(0);
    zoom(1);
    frame();
    expect(at().w).toBe(512);
    expect(waiting.size).toBe(0);
  });

  it("pans at once with the wheel, in pixels, lines or pages, and stops at the edge", () => {
    const { wheel, rest, zoom } = open();
    zoom(1.5);
    settle();
    const { x, y } = at();
    // It must not also scroll the panel behind the map.
    expect(wheel({ deltaX: 40, deltaY: -30 }).defaultPrevented).toBe(true);
    frame();
    expect(at()).toMatchObject({ x: x - 40, y: y + 30 });
    wheel({ deltaY: 2, deltaMode: 1 });
    frame();
    expect(at().y).toBe(y - 2);
    wheel({ deltaY: 1, deltaMode: 2 });
    frame();
    expect(at().y).toBe(y - 242);
    for (let i = 0; i < 9; i++) wheel({ deltaX: 900, deltaY: 900 });
    letGo();
    expect(at()).toMatchObject({ x: 320 - 1280, y: 240 - 960 });
    expect(rest()).toEqual({ cx: 560, cy: 420, zoom: 2 });
  });

  it("lets the wheel through where there is nowhere to pan, but not at an edge", () => {
    // 640 by 160 of its own pixels in 320 by 240: at 1x it is wider than its space, not taller.
    const { wheel, zoom, rest } = open({ size: [40, 10] });
    const taken = (init: WheelEventInit) => wheel(init).defaultPrevented;
    expect(rest()?.zoom).toBe(0.5);
    expect([taken({ deltaY: 40 }), taken({ deltaX: 40 })]).toEqual([false, false]);
    expect(taken({ deltaY: 40, ctrlKey: true })).toBe(true);
    zoom(0.5);
    settle();
    const { x } = at();
    expect(taken({ deltaX: 3, deltaY: 40 })).toBe(false);
    settle();
    expect(at().x).toBe(x);
    expect(taken({ deltaX: 40, deltaY: 3 })).toBe(true);
    // A stray step halfway through a pan is still part of it, until the hand is gone.
    expect(taken({ deltaY: 40 })).toBe(true);
    letGo();
    expect(taken({ deltaY: 40 })).toBe(false);
    for (let i = 0; i < 9; i++) wheel({ deltaX: 900 });
    // Still taken at the edge, or the panel would start to move halfway through a pan.
    expect(taken({ deltaX: 900 })).toBe(true);
  });

  it("takes the wheel as far as the keys go, also on a map smaller than its space", () => {
    // 80 of its own pixels in 240, and 224 at 2.5x: 8 to spare above it, where a ring reaches 8.
    const { wheel, canvas, rest, zoom, stage } = open({ size: [5, 5], marks: [mark("1", 2, 0)] });
    stubStageSize(320, 210);
    act(() => {
      for (const tell of resize) tell();
    });
    const down = () => wheel({ deltaY: -5 }).defaultPrevented;
    // The whole map, with nowhere to go.
    expect(down()).toBe(false);
    zoom(0.5);
    act(() => stage().follow(false));
    const middle = rest()?.cy;
    expect(rest()).toEqual({ cx: 40, cy: 40, zoom: 2.5 });
    fireEvent.keyDown(canvas, { key: "ArrowUp", shiftKey: true });
    expect(rest()?.cy).toBeLessThan(middle ?? 0);
    expect(down()).toBe(true);
  });

  it("leaves the wheel alone on a small map with nobody at its edge", () => {
    const { wheel, zoom } = open({ size: [5, 5], marks: [mark("1", 2)] });
    zoom(-0.5);
    settle();
    expect(wheel({ deltaY: -5 }).defaultPrevented).toBe(false);
  });

  it("gives a downward scroll back to the panel after a step sideways", () => {
    const { wheel, zoom } = open({ size: [40, 10] });
    const taken = (init: WheelEventInit) => wheel(init).defaultPrevented;
    zoom(0.5);
    settle();
    expect(taken({ deltaX: 1, deltaY: 30 })).toBe(false);
    expect(taken({ deltaX: 12, deltaY: 4 })).toBe(true);
    // At most one step too many. A finger never goes straight down, so each step also pans a bit.
    const rest = Array.from({ length: 6 }, () => taken({ deltaX: 1, deltaY: 30 }));
    expect(rest.slice(1)).toEqual([false, false, false, false, false]);
    letGo();
    // Weighed only up to a point, or a long pan would hold on for as long again.
    for (let i = 0; i < 40; i++) taken({ deltaX: 90, deltaY: 2 });
    const after = Array.from({ length: 8 }, () => taken({ deltaX: 1, deltaY: 30 }));
    expect([after[0], after.at(-1)]).toEqual([true, false]);
    letGo();
    // A pan sideways outweighs a few steps that stray.
    for (let i = 0; i < 6; i++) taken({ deltaX: -30, deltaY: 2 });
    expect([1, 2, 3].map(() => taken({ deltaX: 1, deltaY: 30 }))).toEqual([true, true, true]);
  });

  it("joins a pan to a zoom under way, and bends to a new zoom without stopping", () => {
    const { zoom, wheel } = open();
    zoom(1.5);
    for (let i = 0; i < 4; i++) frame();
    const before = at().w;
    wheel({ deltaX: 10 });
    frame();
    expect(at().w).toBeGreaterThan(before);
    expect(at().w).toBeLessThan(1000);
    letGo();
    expect(at().w).toBe(1280);
    zoom(2);
    for (let i = 0; i < 4; i++) frame();
    const turning = at().w;
    zoom(-2);
    frame();
    // It was still growing, so it does for a moment more.
    expect(at().w).toBeGreaterThan(turning);
  });

  it("starts as gently after a long rest as the first time", () => {
    const { zoom } = open();
    const firstFrame = () => {
      zoom(0.5);
      frame();
      const { w } = at();
      zoom(-0.5);
      settle();
      return w;
    };
    const first = firstFrame();
    now += 5000;
    expect(firstFrame()).toBeCloseTo(first, 9);
  });

  it("leaves nothing behind that still listens", () => {
    const media = new EventTarget();
    vi.stubGlobal("matchMedia", () => Object.assign(media, { matches: false }));
    const { store, canvas, wheel, unmount, zoom } = open();
    zoom(1.5);
    settle();
    unmount();
    expect(resize).toHaveLength(0);
    const before = store.getSnapshot();
    media.dispatchEvent(new Event("change"));
    expect(wheel({ deltaX: 10 }).defaultPrevented).toBe(false);
    for (const type of ["gesturestart", "gesturechange", "gestureend"]) {
      const event = Object.assign(new Event(type, { bubbles: true, cancelable: true }), {
        scale: 1.2,
        clientX: 9,
        clientY: 9,
      });
      fireEvent(canvas, event);
      expect(event.defaultPrevented, type).toBe(false);
    }
    expect(waiting.size).toBe(0);
    expect(store.getSnapshot()).toBe(before);
  });

  it("no longer has the pointer on it once it is gone", () => {
    const { store, canvas, unmount } = open();
    fireEvent.pointerMove(canvas, { clientX: 40, clientY: 40 });
    expect(store.getSnapshot().over).toBe(true);
    unmount();
    expect(store.getSnapshot().over).toBe(false);
  });

  describe("with two fingers on the map", () => {
    interface Finger {
      readonly pointerId: number;
      readonly clientX: number;
      readonly clientY: number;
    }
    const left: Finger = { pointerId: 1, clientX: 40, clientY: 8 };
    const right: Finger = { pointerId: 2, clientX: 200, clientY: 8 };
    const touch = { pointerType: "touch" };
    const both = () => {
      const stage = open({ pickedKey: "people#1" });
      for (const finger of [left, right])
        fireEvent.pointerDown(stage.canvas, { ...touch, ...finger });
      /** What a browser sends as one lifts, or is taken by the system. jsdom knows no fingers. */
      const lift = (gone: Finger, targetTouches: Finger[], type = "touchend") => {
        fireEvent.pointerLeave(stage.canvas, { ...touch, ...gone });
        fireEvent(stage.canvas, Object.assign(new Event(type), { targetTouches }));
      };
      return { ...stage, lift, isOver: () => stage.store.getSnapshot().over };
    };

    it.each([
      ["first", "touchend", left, right],
      ["second", "touchend", right, left],
      ["first", "touchcancel", left, right],
    ])("still has a finger on it once the %s one is gone (%s)", (_which, type, gone, stays) => {
      const { lift, isOver } = both();
      lift(gone, [stays], type);
      expect(isOver()).toBe(true);
      lift(stays, [], type);
      expect(isOver()).toBe(false);
    });

    it("goes by where the finger that stays is", () => {
      const { lift, rest, store } = both();
      const pointed = () => store.getSnapshot().pointed;
      const { cx, cy, zoom } = rest() ?? { cx: 0, cy: 0, zoom: 1 };
      const onThem = { clientX: 160 + (8 - cx) * zoom, clientY: 120 + (8 - cy) * zoom };
      expect(pointed()).toBe(false);
      lift(right, [{ ...left, ...onThem }]);
      expect(pointed()).toBe(true);
      lift(left, []);
      expect(pointed()).toBe(false);
    });

    it("holds nothing for good once the map is gone under them", () => {
      const { isOver, unmount } = both();
      unmount();
      expect(isOver()).toBe(false);
    });
  });

  it("draws the pick again when the project's colour changes, until it is left", async () => {
    const { canvas, unmount } = open({ pickedKey: "people#1" });
    settle();
    const themed = document.documentElement;
    const before = drawn.length;
    themed.dataset.scheme = "teal";
    await Promise.resolve();
    expect(drawn).toHaveLength(before + 1);
    expect(canvas.isConnected).toBe(true);
    unmount();
    themed.dataset.scheme = "amber";
    await Promise.resolve();
    expect(drawn).toHaveLength(before + 1);
    themed.removeAttribute("data-scheme");
  });

  it("does not tell React about every step of a pan", () => {
    const { store, wheel, zoom } = open();
    zoom(1.5);
    settle();
    const heard = vi.fn();
    let before = store.getSnapshot();
    store.subscribe(() => {
      if (store.getSnapshot() !== before) heard();
      before = store.getSnapshot();
    });
    for (let i = 0; i < 20; i++) {
      wheel({ deltaX: 5 });
      frame();
    }
    expect(heard).not.toHaveBeenCalled();
    letGo();
    expect(heard).toHaveBeenCalledTimes(1);
  });

  it("turns whole map off when you pan or zoom", () => {
    for (const move of ["button", "pinch", "pan", "keys"] as const) {
      const { store, wheel, stage, zoom, canvas } = open();
      const follow = () => store.getSnapshot().follow;
      const pan = () => {
        if (move === "pan") wheel({ deltaX: 40 });
        else fireEvent.keyDown(canvas, { key: "ArrowRight", shiftKey: true });
      };
      expect(follow()).toBe("whole");
      if (move === "button") zoom(0.5);
      if (move === "pinch") wheel({ deltaY: -40, ctrlKey: true });
      if (move === "pan" || move === "keys") {
        // All of it is in view, so there is nowhere to pan to.
        pan();
        expect(follow()).toBe("whole");
        zoom(1.5);
        act(() => store.dispatch({ type: "follow", follow: "whole" }));
        pan();
      }
      expect(follow()).toBe("free");
      act(() => stage().follow(true));
      expect(store.getSnapshot()).toMatchObject({
        follow: "whole",
        camera: { cx: 320, cy: 240, zoom: 0.5 },
      });
      cleanup();
    }
  });

  it("pans with Shift and an arrow key, and keeps the pick", () => {
    const { canvas, rest, onPick, zoom } = open();
    zoom(1.5);
    fireEvent.keyDown(canvas, { key: "ArrowRight", shiftKey: true });
    fireEvent.keyDown(canvas, { key: "ArrowUp", shiftKey: true });
    expect(rest()).toEqual({ cx: 360, cy: 210, zoom: 2 });
    expect(onPick).not.toHaveBeenCalled();
  });
});

describe("A map too large for half a step", () => {
  /** 1600 of its own pixels each way, so all of it fits at 0.15x. */
  const large = { size: [100, 100] } as const;
  const LEAST = 0.15;
  const pinchOut = { deltaY: 120, ctrlKey: true, clientX: 40, clientY: 40 };

  it("shows all of it, and finds the square under a click", () => {
    const { rest, canvas, onSquare } = open(large);
    expect(rest()).toEqual({ cx: 800, cy: 800, zoom: LEAST });
    expect(at()).toEqual({ x: 40, y: 0, w: 240, h: 240 });
    fireEvent.click(canvas, { clientX: 40 + 2.4 * 70.5, clientY: 2.4 * 99.5 });
    expect(onSquare).toHaveBeenLastCalledWith(70, 99, []);
  });

  it("zooms in to a half and on, and back out to the whole map and no further", () => {
    const { store, rest, stage } = open(large);
    const now = () => [rest()?.zoom, store.getSnapshot().follow];
    const press = (by: 1 | -1) => {
      stage().zoom(by);
      return now();
    };
    expect(store.getSnapshot().least).toBe(LEAST);
    expect([press(1), press(1)]).toEqual([
      [0.5, "free"],
      [1, "free"],
    ]);
    expect([press(-1), press(-1), press(-1)]).toEqual([
      [0.5, "free"],
      [LEAST, "whole"],
      [LEAST, "whole"],
    ]);
    expect(rest()).toEqual({ cx: 800, cy: 800, zoom: LEAST });
  });

  it("pinches between a half and the whole map, and never rests between them", () => {
    const { store, rest, stage, wheel } = open(large);
    stage().zoom(1);
    settle();
    wheel(pinchOut);
    frame();
    expect(at().w / 1600).toBeCloseTo(0.5 * Math.exp(-0.5), 9);
    letGo();
    expect(rest()).toEqual({ cx: 800, cy: 800, zoom: LEAST });
    expect(at().w).toBeCloseTo(240, 9);
    expect(store.getSnapshot().follow).toBe("whole");
    wheel(pinchOut);
    expect(waiting.size).toBe(0);
    // Hardly out from a half, which is nearer than the whole map.
    stage().zoom(1);
    settle();
    wheel({ ...pinchOut, deltaY: 2 });
    letGo();
    expect(rest()?.zoom).toBe(0.5);
    stage().zoom(-1);
    settle();
    // In and back out again before letting go.
    wheel({ ...pinchOut, deltaY: -20 });
    wheel(pinchOut);
    letGo();
    expect(store.getSnapshot()).toMatchObject({ follow: "whole", camera: { zoom: LEAST } });
    for (let i = 0; i < 4; i++) wheel({ ...pinchOut, deltaY: -20 });
    letGo();
    expect(rest()?.zoom).toBe(0.5);
    expect(store.getSnapshot().follow).toBe("free");
  });

  it("is still whole when you come back, also to a space of another size", () => {
    const first = open(large);
    settle();
    first.unmount();
    const second = open({ ...large, store: first.store });
    expect(second.rest()).toEqual({ cx: 800, cy: 800, zoom: LEAST });
    second.unmount();
    stubStageSize(320, 160);
    expect(open({ ...large, store: first.store }).rest()?.zoom).toBe(0.1);
  });
});

describe("Pinching", () => {
  const spot = { clientX: 200, clientY: 90 };
  const under = () => {
    const { x, y, w } = at();
    const zoom = w / 640;
    return [(spot.clientX - x) / zoom, (spot.clientY - y) / zoom] as const;
  };

  it("keeps the spot under the pointer through a whole pinch, then rests at a half step", () => {
    const { wheel, rest, zoom } = open();
    zoom(2);
    settle();
    const [x, y] = under();
    const stays = () => {
      expect(under()[0]).toBeCloseTo(x, 0);
      expect(under()[1]).toBeCloseTo(y, 0);
    };
    for (let i = 0; i < 12; i++) {
      // The page itself must not zoom.
      expect(wheel({ deltaY: -3, ctrlKey: true, ...spot }).defaultPrevented).toBe(true);
      frame();
      stays();
    }
    expect(at().w / 640).toBeCloseTo(2.5 * Math.exp(0.36), 6);
    act(() => vi.advanceTimersByTime(200));
    expect(rest()?.zoom).toBe(3.5);
    for (let i = 0; i < 200 && waiting.size > 0; i++) {
      frame();
      stays();
    }
    expect(at().w / 640).toBe(3.5);
  });

  it("moves at least one step for one notch of a mouse wheel, at every zoom", () => {
    for (const deltaY of [-120, 120])
      for (let from = 1; from <= 5.5; from += 0.5) {
        const { wheel, rest, zoom } = open();
        zoom(from - 0.5);
        settle();
        wheel({ deltaY, ctrlKey: true, ...spot });
        letGo();
        const by = (rest()?.zoom ?? 0) - from;
        expect(Math.abs(by)).toBeGreaterThanOrEqual(0.5);
        expect(Math.sign(by)).toBe(-Math.sign(deltaY));
        cleanup();
      }
  });

  const gesture = (canvas: HTMLElement, type: string, scale = 1) => {
    const event = Object.assign(new Event(type, { bubbles: true, cancelable: true }), {
      scale,
      ...spot,
    });
    fireEvent(canvas, event);
    frame();
    return event.defaultPrevented;
  };
  /** Longer than the hand may rest between two wheel events. */
  const pause = () => {
    act(() => vi.advanceTimersByTime(1000));
    settle();
  };

  it("reads a trackpad pinch the way WebKit sends it", () => {
    const { canvas, rest, zoom } = open();
    zoom(1.5);
    settle();
    const [x] = under();
    expect(gesture(canvas, "gesturestart")).toBe(true);
    expect(gesture(canvas, "gesturechange", 1.2)).toBe(true);
    expect(gesture(canvas, "gesturechange", 1.5)).toBe(true);
    expect(at().w / 640).toBeCloseTo(3, 9);
    expect(under()[0]).toBeCloseTo(x, 0);
    gesture(canvas, "gestureend", 1.5);
    expect(rest()?.zoom).toBe(3);
  });

  it("stays with the fingers through a slow pinch, and rests only once they are gone", () => {
    const { canvas, rest, zoom, wheel } = open();
    zoom(1.5);
    settle();
    gesture(canvas, "gesturestart");
    for (const scale of [1.05, 1.1, 1.17]) {
      gesture(canvas, "gesturechange", scale);
      pause();
      expect(at().w / 640).toBeCloseTo(2 * scale, 9);
    }
    // The fingers can pan at the same time, which must not end it either.
    const { x, w } = at();
    wheel({ deltaX: 20 });
    pause();
    expect(at()).toMatchObject({ x: x - 20, w });
    expect(rest()?.zoom).toBe(2);
    gesture(canvas, "gestureend", 1.17);
    settle();
    expect(rest()?.zoom).toBe(2.5);
    expect(at().w / 640).toBe(2.5);
    // A pinch by wheel has no end of its own, so there a pause is the end again.
    wheel({ deltaY: -10, ctrlKey: true, ...spot });
    letGo();
    expect(at().w / 640).toBe(3);
  });

  it("rests when the end of a pinch never comes", () => {
    const ends: Record<string, (canvas: HTMLElement, leave: () => void) => void> = {
      "the window loses focus": () => fireEvent.blur(window),
      "the map is left": (_canvas, leave) => leave(),
      "another pinch starts": (canvas) => gesture(canvas, "gesturestart"),
    };
    for (const [why, end] of Object.entries(ends)) {
      const { canvas, rest, zoom, unmount } = open();
      zoom(1.5);
      settle();
      gesture(canvas, "gesturestart");
      gesture(canvas, "gesturechange", 1.2);
      pause();
      expect(rest()?.zoom, why).toBe(2);
      end(canvas, unmount);
      expect(rest()?.zoom, why).toBe(2.5);
      cleanup();
    }
  });

  it("rests when the wheel shows that a pinch without an end is over", () => {
    const lost = () => {
      const map = open({ size: [40, 10] });
      gesture(map.canvas, "gesturestart");
      gesture(map.canvas, "gesturechange", 1.2);
      pause();
      expect(at().w / 640).toBeCloseTo(0.6, 9);
      return map;
    };
    // WebKit sends no Ctrl and wheel during a pinch of its own, not even at the smallest zoom.
    const pinched = lost();
    pinched.wheel({ deltaY: 900, ctrlKey: true, ...spot });
    letGo();
    pinched.wheel({ deltaY: 900, ctrlKey: true, ...spot });
    letGo();
    expect(at().w / 640).toBe(0.5);
    expect(pinched.wheel({ deltaY: 40 }).defaultPrevented).toBe(false);
    cleanup();

    // Also when that wheel can't zoom any further.
    const near = open();
    near.zoom(5);
    settle();
    gesture(near.canvas, "gesturestart");
    gesture(near.canvas, "gesturechange", 2);
    expect(near.rest()?.zoom).toBe(5.5);
    near.wheel({ deltaY: -30, ctrlKey: true, ...spot });
    letGo();
    expect(near.rest()?.zoom).toBe(6);
    cleanup();

    const { wheel, canvas } = lost();
    const steps = (count: number) =>
      Array.from({ length: count }, () => {
        const taken = wheel({ deltaY: 40 }).defaultPrevented;
        act(() => vi.advanceTimersByTime(100));
        return taken;
      });
    expect(steps(15)).not.toContain(false);
    // The fingers were still there after all.
    gesture(canvas, "gesturechange", 1.21);
    expect(steps(15)).not.toContain(false);
    expect(steps(10).at(-1)).toBe(false);
    settle();
    expect(at().w / 640).toBe(0.5);
  });

  it("pans from where a held pinch is, also beyond the map's edge", () => {
    const { canvas, wheel, zoom } = open();
    zoom(1.5);
    for (let i = 0; i < 9; i++) wheel({ deltaX: 900, deltaY: 900 });
    letGo();
    gesture(canvas, "gesturestart");
    gesture(canvas, "gesturechange", 0.7);
    const { x, w } = at();
    const gap = 320 - (x + w);
    expect(gap).toBeGreaterThan(20);
    const step = (deltaX: number) => {
      wheel({ deltaX });
      frame();
      return at().x - x;
    };
    // Further out there is nothing, and back is only as far as the fingers go.
    expect(step(10)).toBeCloseTo(0, 6);
    expect(step(-6)).toBeCloseTo(6, 6);
    gesture(canvas, "gestureend", 0.7);
    settle();
    expect(at().x + at().w).toBeGreaterThanOrEqual(320);
  });

  it("goes back to rest without a jump when a pan follows a pinch at the edge", () => {
    const { wheel, zoom, rest } = open();
    zoom(1.5);
    for (let i = 0; i < 9; i++) wheel({ deltaX: 900, deltaY: 900 });
    letGo();
    // Around the corner that is furthest from the edge, so a gap opens there.
    for (let i = 0; i < 4; i++) wheel({ deltaY: 10, ctrlKey: true, clientX: 0, clientY: 0 });
    frame();
    const { x, w } = at();
    expect(x + w).toBeLessThan(250);
    wheel({ deltaX: -4 });
    frame();
    expect(at().x + at().w).toBeLessThan(290);
    expect(letGo()).toBeGreaterThan(10);
    expect(rest()?.zoom).toBe(1.5);
    expect(at().x + at().w).toBeGreaterThanOrEqual(320);
  });

  it("can't push a small map away by zooming beside it", () => {
    const { wheel } = open({ size: [2, 2] });
    for (let i = 0; i < 9; i++) wheel({ deltaY: 30, ctrlKey: true, clientX: 2, clientY: 2 });
    letGo();
    for (let i = 0; i < 9; i++) wheel({ deltaY: -30, ctrlKey: true, clientX: 2, clientY: 2 });
    frame();
    const { x, w } = at();
    expect(x + w).toBeGreaterThan(32);
    expect(x).toBeLessThan(288);
    letGo();
    expect(at().x).toBe((320 - at().w) / 2);
  });
});

describe("What the camera keeps", () => {
  it("keeps your view when you leave the map and come back", () => {
    const first = open();
    first.zoom(1.5);
    settle();
    first.wheel({ deltaX: 100, deltaY: 60 });
    frame();
    const seen = at();
    // Left before the camera was told to rest.
    first.unmount();
    drawn = [];
    open({ store: first.store });
    expect(at()).toEqual(seen);
    expect(settle()).toBeLessThanOrEqual(1);
  });

  it("follows the whole map to a new size, and keeps your own view through one", () => {
    const { stage, rest, zoom, store, canvas, show } = open({ size: [8, 6] });
    const grow = (width: number, height: number) => {
      stubStageSize(width, height);
      act(() => {
        for (const tell of resize) tell();
      });
      settle();
    };
    grow(640, 480);
    expect(rest()).toEqual({ cx: 64, cy: 48, zoom: 4.5 });
    zoom(1.5);
    grow(320, 240);
    expect(rest()).toEqual({ cx: 64, cy: 48, zoom: 6 });
    // A map that is followed is always whole, on either side of half a step.
    act(() => stage().follow(true));
    const zooms = [32, 48, 64, 100, 48].map((width) => {
      grow(width, width);
      return rest()?.zoom;
    });
    expect(zooms).toEqual([0.25, 0.375, 0.5, 0.5, 0.375]);
    grow(64, 64);
    zoom(0.5);
    zoom(-0.5);
    grow(32, 32);
    // Your own zoom stays, as it is not the whole map any more.
    expect(store.getSnapshot()).toMatchObject({
      follow: "free",
      camera: { zoom: 0.5 },
      least: 0.25,
    });
    act(() => stage().follow(true));
    grow(320, 240);
    zoom(9);
    // Hidden for a moment, and picked on while it is.
    grow(0, 0);
    show({ pickedKey: "people#1" });
    settle();
    expect(rest()).toEqual({ cx: 64, cy: 48, zoom: 6 });
    expect([canvas.width, canvas.height]).toEqual([320, 240]);
  });

  it("keeps whoever is picked in view at a new size, unless you had moved off them", () => {
    const { store, rest, zoom, show, wheel } = open({ marks: [mark("1", 36, 4)] });
    const resizeTo = (width: number, height: number) => {
      stubStageSize(width, height);
      act(() => {
        for (const tell of resize) tell();
      });
      settle();
    };
    const isInView = () => {
      const { cx = 0, zoom: by = 1 } = rest() ?? {};
      const width = document.querySelector(".crt-map-stage")?.clientWidth ?? 0;
      return 36 * 16 >= cx - width / by / 2 && 37 * 16 <= cx + width / by / 2;
    };
    show({ pickedKey: "people#1" });
    resizeTo(300, 240);
    // The whole map stays whole.
    expect(store.getSnapshot().follow).toBe("whole");
    resizeTo(640, 480);
    zoom(1);
    wheel({ deltaX: 9000, deltaY: -9000 });
    letGo();
    expect(isInView()).toBe(true);
    resizeTo(200, 240);
    expect(isInView()).toBe(true);
    for (let i = 0; i < 9; i++) wheel({ deltaX: -900 });
    letGo();
    expect(isInView()).toBe(false);
    const { cx } = rest() ?? {};
    resizeTo(220, 240);
    expect(rest()?.cx).toBeCloseTo(Math.max(cx ?? 0, 0), -2);
    expect(isInView()).toBe(false);
  });

  describe("when someone is to be shown before the stage has a size", () => {
    const far = mark("1", 36, 26);
    const camera = { cx: 60, cy: 60, zoom: 4 };
    /** Comes back to a zoomed-in view, away from `far`, and is asked for them at once. */
    function comeBack(follow: "free" | "whole" = "free") {
      stubStageSize(0, 0);
      const store = createMapStore();
      store.dispatch({ type: "openMap", mapId: "deck" });
      store.dispatch({ type: "rest", mapId: "deck", camera, least: 0.5 });
      store.dispatch({ type: "follow", follow });
      const opened = open({ store, marks: [far, mark("2", 1)], pickedKey: "people#1" });
      act(() => opened.stage().reveal(far));
      const measure = () => {
        stubStageSize(320, 240);
        act(() => {
          for (const tell of resize) tell();
        });
        settle();
      };
      return { ...opened, measure };
    }

    it("shows them as soon as it has one, once", () => {
      const { rest, measure, wheel } = comeBack();
      expect(rest()).toEqual(camera);
      measure();
      const { cx = 0, cy = 0, zoom = 1 } = rest() ?? {};
      expect(zoom).toBe(4);
      expect(Math.abs(cx - 36.5 * 16)).toBeLessThanOrEqual(40 - 8);
      expect(Math.abs(cy - 26.5 * 16)).toBeLessThanOrEqual(30 - 8);
      for (let i = 0; i < 9; i++) wheel({ deltaX: -900 });
      letGo();
      const moved = rest();
      measure();
      expect(rest()).toEqual(moved);
    });

    it("forgets them when the pick changes first, also when it changes back", () => {
      const { rest, measure, show } = comeBack();
      show({ pickedKey: "people#2" });
      show({ pickedKey: "people#1" });
      measure();
      expect(rest()).toEqual(camera);
    });

    it("keeps the whole map whole", () => {
      const { rest, measure, store } = comeBack("whole");
      measure();
      expect(rest()).toEqual({ cx: 320, cy: 240, zoom: 0.5 });
      expect(store.getSnapshot().follow).toBe("whole");
    });
  });

  it("keeps your view when a newer version arrives, and stays on a map that shrank", () => {
    const { show, rest, wheel, zoom } = open();
    zoom(1.5);
    settle();
    wheel({ deltaX: 9000, deltaY: 9000 });
    letGo();
    show({ image: art(40, 30) });
    expect(rest()).toEqual({ cx: 560, cy: 420, zoom: 2 });
    show({ image: art(30, 30) });
    expect(rest()).toEqual({ cx: 400, cy: 420, zoom: 2 });
  });

  it("is as large as its space on any screen, whatever the zoom", () => {
    vi.stubGlobal("devicePixelRatio", 1.5);
    stubStageSize(321, 240);
    const { canvas, zoom } = open();
    expect([canvas.width, canvas.height]).toEqual([482, 360]);
    expect(Number.parseFloat(canvas.style.width) * 1.5).toBeCloseTo(482, 3);
    zoom(4);
    settle();
    expect([canvas.width, canvas.height]).toEqual([482, 360]);
    const { x, y } = at();
    for (const edge of [x * 1.5, y * 1.5]) expect(edge).toBeCloseTo(Math.round(edge), 6);
  });

  it("draws again when the window moves to a sharper screen", () => {
    const media = new EventTarget();
    vi.stubGlobal("matchMedia", () => Object.assign(media, { matches: false }));
    vi.stubGlobal("devicePixelRatio", 1);
    const { canvas } = open();
    vi.stubGlobal("devicePixelRatio", 2);
    media.dispatchEvent(new Event("change"));
    settle();
    expect([canvas.width, canvas.height]).toEqual([640, 480]);
  });
});

describe("Following the change", () => {
  /** 60 by 40 squares, so all of it fits at below half a step. They stand at 20 across, 20 down. */
  const SIZE = [60, 40] as const;
  const who: MapMark = { ...mark("1", 20), reach: { squares: 4, directions: ["down"] } };
  const seesDown = (squares: number): MapMark["reach"] => ({ squares, directions: ["down"] });
  const PICK = { mapId: "deck", key: "people#1" };
  const at20 = (max: number) => ({ base: { kind: "u8", value: 20 } as const, min: 0, max });
  const PLACE: Place = {
    rev: 1,
    ref: { schema_id: "people", id: "1" },
    x: { field: "x", ...at20(SIZE[0] - 1) },
    y: { field: "y", ...at20(SIZE[1] - 1) },
    locked: false,
  };
  function follow({ isOn = true, ...options }: Options & { readonly isOn?: boolean } = {}) {
    const store = options.store ?? createMapStore();
    if (!options.store) store.dispatch({ type: "openMap", mapId: "deck" });
    store.dispatch({ type: "pick", pick: PICK });
    store.dispatch({ type: "place", key: PICK.key, place: PLACE });
    const others = [mark("2", 1), mark("3", 58, 38)];
    const start = { size: SIZE, marks: [who, ...others], pickedKey: PICK.key, canMove: () => true };
    const stage = open({ ...start, picks: true, ...options, store });
    /** Shows them moved, as the editor would once a value changed. */
    const move = (after: Partial<MapMark>, showing: "now" | "after" = "after") => {
      const sides = { now: who, after: { ...who, ...after } };
      const look = lookOf(...SIZE, [sides[showing], ...others]);
      act(() => stage.show({ look, sides, showing, pickedKey: PICK.key }));
    };
    const press = (on = true) => act(() => stage.stage().follow(on, "change"));
    if (isOn) press();
    settle();
    return { ...stage, move, press, follows: () => store.getSnapshot().follow };
  }
  /** Whether these squares are on the stage where the camera rests, with their edges. */
  const shows = (camera: Camera | null, clear: Rect, ...squares: { x: number; y: number }[]) =>
    camera !== null &&
    squares.every(({ x, y }) => {
      const across = clear.w / 2 + (x * 16 - camera.cx) * camera.zoom;
      const down = clear.h / 2 + (y * 16 - camera.cy) * camera.zoom;
      const size = 16 * camera.zoom;
      return across >= 0 && across + size <= clear.w && down >= 0 && down + size <= clear.h;
    });

  it("frames the old place, the new place and the sight line, and dims the rest", () => {
    const { move, rest } = follow();
    move({ x: 28 });
    settle();
    // Squares 20 to 28 across and 20 to 24 down, which are 144 by 80 of its own pixels.
    expect(rest()).toEqual({ cx: 24.5 * 16, cy: 22.5 * 16, zoom: 2 });
    // With room around it for the rings, at 2x around the middle of 320 by 240.
    expect(dims.at(-1)?.rect).toEqual([16 - 8, 40 - 8, 288 + 16, 160 + 16]);
    expect(dims.at(-1)?.by).toBeGreaterThan(0.4);
    move({ x: 20, y: 10, reach: seesDown(1) });
    settle();
    expect(shows(rest(), ALL, { x: 20, y: 10 }, { x: 20, y: 24 })).toBe(true);
    // Now is the same picture, so nobody is walked out of it and nothing moves.
    const [camera, corner] = [rest(), at()];
    move({ x: 20, y: 10, reach: seesDown(1) }, "now");
    settle();
    expect([rest(), at()]).toEqual([camera, corner]);
  });

  it("gets dark around what is followed from the first frame", () => {
    const { press } = follow({ isOn: false });
    press();
    for (let i = 0; i < 5; i++) frame();
    expect(dims.length).toBeGreaterThan(3);
    const zoom = at().w / (SIZE[0] * 16);
    const [x = 0, y = 0, w = 0, h = 0] = dims.at(-1)?.rect ?? [];
    // Square 20 across and 20 to 24 down, with 8 px around it for the rings.
    expect([x - at().x, y - at().y, w, h].map((side) => side / zoom)).toEqual(
      [320 - 8 / zoom, 320 - 8 / zoom, 16 + 16 / zoom, 80 + 16 / zoom].map((side) =>
        expect.closeTo(side, -1),
      ),
    );
  });

  it("goes on with one movement as the values change", () => {
    const { move } = follow();
    let last = at();
    const steps: number[] = [];
    for (const x of [22, 24, 26, 28, 30]) {
      move({ x });
      for (let i = 0; i < 3; i++) {
        frame();
        steps.push(Math.hypot(at().x - last.x, at().y - last.y));
        last = at();
      }
    }
    settle();
    expect(Math.max(...steps)).toBeLessThan(60);
    expect(steps.filter((step) => step > 0).length).toBeGreaterThan(10);
  });

  it("does not move the map during a drag", () => {
    const { canvas, store, move, rest } = follow();
    const [camera, corner] = [rest(), at()];
    const [startX, startY] = [at().x + 20.5 * 40, at().y + 20.5 * 40];
    const send = (type: "pointerDown" | "pointerMove" | "pointerUp", x: number) =>
      fireEvent[type](canvas, {
        pointerId: 1,
        buttons: type === "pointerUp" ? 0 : 1,
        clientX: startX + x,
        clientY: startY,
      });
    send("pointerDown", 0);
    for (const x of [10, 60, 80]) {
      send("pointerMove", x);
      settle();
      expect([rest(), at()]).toEqual([camera, corner]);
    }
    expect(store.getSnapshot().drag?.to).toEqual({ x: 22, y: 20 });
    // Where they can be dropped isn't dimmed.
    const before = dims.length;
    for (const tell of resize) act(tell);
    expect(dims.length).toBe(before);
    // Neither a new version nor a sprite that is read moves it.
    move({});
    settle();
    expect(at()).toEqual(corner);
    send("pointerUp", 80);
    move({ x: 22 });
    settle();
    expect(rest()).toEqual({ cx: 21.5 * 16, cy: 22.5 * 16, zoom: 2.5 });
    expect(dims.length).toBeGreaterThan(before);
  });

  const GOALS = ["change", "whole", "free"] as const;
  /** Takes them along by 1 square while the map is on its way to one of these. */
  function grab(
    what: (typeof GOALS)[number] | ((map: ReturnType<typeof follow>) => void),
    options: Options = {},
  ) {
    const map = follow({ isOn: false, ...options });
    if (typeof what === "function") what(map);
    else if (what === "whole") {
      map.press();
      settle();
      act(() => map.stage().follow(true));
    } else if (what === "change") map.press();
    else act(() => map.zoom(1.5));
    const goal = map.rest();
    for (let i = 0; i < 6; i++) frame();
    const size = at().w / SIZE[0];
    const [clientX, clientY] = [at().x + 20.5 * size, at().y + 20.5 * size];
    const send = (type: "pointerDown" | "pointerMove" | "pointerUp", x: number) =>
      fireEvent[type](map.canvas, {
        pointerId: 1,
        buttons: type === "pointerUp" ? 0 : 1,
        clientX: clientX + x * size,
        clientY,
      });
    send("pointerDown", 0);
    send("pointerMove", 1);
    const to = () => map.store.getSnapshot().drag?.to;
    expect(to()).toEqual({ x: 21, y: 20 });
    return { ...map, goal, send, to, pointer: { x: clientX + size, y: clientY } };
  }

  it.each(GOALS)(
    "holds a map still that was on its way when someone is grabbed, then goes on to %s",
    (what) => {
      const { move, rest, follows, goal, send, to } = grab(what);
      const held = at();
      settle();
      send("pointerMove", 2);
      settle();
      expect([at(), to()]).toEqual([held, { x: 22, y: 20 }]);
      // The buttons are where the map is.
      const layer = document.querySelector<HTMLElement>(".crt-map-marks");
      const zoomed = Number(/scale\(([\d.]+)\)/.exec(layer?.style.transform ?? "")?.[1]);
      expect(zoomed).toBeCloseTo(held.w / (SIZE[0] * 16), 1);
      send("pointerUp", 2);
      move({ x: 22 });
      settle();
      expect(at()).not.toEqual(held);
      const framed = { cx: 21.5 * 16, cy: 22.5 * 16, zoom: 2.5 };
      expect([follows(), rest()]).toEqual([what, what === "change" ? framed : goal]);
    },
  );

  type Grabbed = ReturnType<typeof grab>;
  const space: { current: MapSpace } = { current: { ...filled(ALL), full: false } };
  const lay = ({ stage }: Grabbed, next: Partial<MapSpace>) => {
    space.current = { ...space.current, ...next };
    act(() => stage().measure());
  };
  const focusOn = (name: string) => {
    const buttons = [...document.querySelectorAll<HTMLElement>(".crt-map-mark")];
    act(() => buttons.find((one) => one.ariaLabel?.startsWith(name))?.focus());
  };
  const MEANWHILE: Record<string, (map: Grabbed) => void> = {
    "Shift and an arrow": ({ canvas }) =>
      fireEvent.keyDown(canvas, { key: "ArrowRight", shiftKey: true }),
    "zooming in": ({ stage }) => act(() => stage().zoom(1)),
    "zooming out": ({ stage }) => act(() => stage().zoom(-1)),
    "focus on someone far away": () => focusOn("Person 3"),
    "focus on whoever is dragged": () => focusOn("Person 1"),
    "a wheel": ({ wheel }) => wheel({ deltaX: 30, deltaY: 10 }),
    "two turns of a wheel": ({ wheel }) => {
      wheel({ deltaX: 30 });
      frame();
      wheel({ deltaX: 30 });
    },
    "a pinch": ({ wheel }) => wheel({ deltaY: -7, ctrlKey: true, clientX: 90, clientY: 50 }),
    "Whole map": ({ stage }) => act(() => stage().follow(true)),
    "Whole map, off": ({ stage }) => act(() => stage().follow(false)),
    "Follow change": ({ press }) => press(),
    "Follow change, off": ({ press }) => press(false),
    "a filled window": (map) => lay(map, { full: true, clear: [{ ...ALL, w: 250 }] }),
    "a filled window and back": (map) => {
      lay(map, { full: true, clear: [{ ...ALL, w: 250 }] });
      frame();
      lay(map, { full: false, clear: [ALL] });
    },
    "another size": (map) => lay(map, { clear: [{ ...ALL, h: 180 }] }),
    "a new version": ({ show }) =>
      show({ look: lookOf(...SIZE, [who, mark("3", 58, 38)]), pickedKey: PICK.key, rev: 2 }),
    "a smaller map": ({ show }) =>
      show({ look: lookOf(50, 30, [who]), image: art(50, 30), pickedKey: PICK.key, rev: 2 }),
    nothing: () => {},
  };
  it.each(
    Object.entries(MEANWHILE).flatMap(([name, go]) =>
      GOALS.flatMap((goal) =>
        (["later", "at once"] as const).map((when) => [name, goal, when, go] as const),
      ),
    ),
  )(
    "rests only on a sharp zoom after %s while it is held on its way to %s, let go %s",
    (name, what, when, go) => {
      space.current = { ...filled(ALL), full: false };
      const map = grab(what, { space });
      const { store, rest, follows, send, to, pointer, move } = map;
      const rests: (Camera | null)[] = [];
      const stop = store.subscribe(() => rests.push(rest()));
      go(map);
      if (when === "later") {
        letGo();
        // They are still where the pointer is.
        const square = at().h / (name === "a smaller map" ? 30 : 40);
        const across = Math.floor((pointer.x - at().x) / square);
        expect(to()?.x).toBe(across);
      }
      send("pointerUp", 1);
      move({ x: 21 });
      letGo();
      stop();
      const between = rests.filter((one) => one && one.zoom >= 0.5 && one.zoom % 0.5 !== 0);
      expect(between).toEqual([]);
      const { zoom = 0 } = rest() ?? {};
      expect(at().w / (SIZE[0] * 16)).toBeCloseTo(zoom, 5);
      if (zoom < 0.5) expect(follows()).not.toBe("free");
      expect(zoom >= 0.5 ? zoom % 0.5 : 0).toBe(0);
    },
  );

  it("starts from where the map was going when it is moved while someone is held", () => {
    const { goal, rest, canvas } = grab("free");
    fireEvent.keyDown(canvas, { key: "ArrowRight", shiftKey: true });
    expect(rest()).toEqual({ ...goal, cx: (goal?.cx ?? 0) + 320 / 4 / (goal?.zoom ?? 1) });
    cleanup();
    const closer = grab("free");
    act(() => closer.stage().zoom(1));
    expect(closer.rest()).toEqual({ ...closer.goal, zoom: (closer.goal?.zoom ?? 0) + 0.5 });
    cleanup();
    // Someone who will be in view anyway moves nothing now.
    const { to } = grab("free", { marks: [who, mark("4", 30, 20)] });
    const held = at();
    focusOn("Person 4");
    settle();
    expect([at(), to()]).toEqual([held, { x: 21, y: 20 }]);
    cleanup();
    // A hand moves the map from where it is seen, and that stays in the middle.
    const panned = grab("free");
    panned.wheel({ deltaX: 90 });
    frame();
    const middle = () => (160 - at().x) / at().w;
    const seen = middle();
    letGo();
    expect(middle()).toBeCloseTo(seen, 4);
    expect(panned.rest()?.cx).not.toBeCloseTo(panned.goal?.cx ?? 0, 0);
    cleanup();
    // Pressed on its way there, Whole map is turned off, as it would be once it is there.
    stubStageSize(960, 720);
    const all = grab("whole");
    act(() => all.stage().follow(false));
    expect(all.follows()).toBe("free");
  });

  it("goes back to where the map was before the window was filled, also with someone held", () => {
    space.current = { ...filled(ALL), full: false };
    let before: Camera | null = null;
    const map = grab(
      (map) => {
        map.press();
        // By hand, and still in view, which a narrower part has to be moved for.
        fireEvent.keyDown(map.canvas, { key: "ArrowRight", shiftKey: true });
        settle();
        before = map.rest();
        lay(map as Grabbed, { full: true, clear: [{ x: 0, y: 0, w: 120, h: 240 }] });
      },
      { space },
    );
    expect(map.goal).not.toEqual(before);
    lay(map, { full: false, clear: [ALL] });
    map.send("pointerUp", 1);
    settle();
    expect(map.rest()).toEqual(before);
  });

  it("fits the picked person when nothing has changed, and is off with nobody picked", () => {
    const { rest, follows, store, show, press } = follow();
    // They see 4 down, which would fit at 2.5x.
    expect(rest()).toEqual({ cx: 20.5 * 16, cy: 22.5 * 16, zoom: 2.5 });
    expect([follows(), dims.at(-1)?.by]).toEqual(["change", expect.closeTo(0.5, 1)]);
    const mine = rest();
    act(() => store.dispatch({ type: "clearPick" }));
    show({ pickedKey: null });
    settle();
    const before = dims.length;
    for (const tell of resize) act(tell);
    expect([rest(), follows(), dims.length]).toEqual([mine, "free", before]);
    press();
    expect([rest(), follows()]).toEqual([mine, "free"]);
  });

  it("comes no closer than 3x, or than the whole map does", () => {
    const { rest, move } = follow({ marks: [{ ...who, reach: undefined }] });
    expect(rest()).toEqual({ cx: 20.5 * 16, cy: 20.5 * 16, zoom: 3 });
    move({ x: 21, reach: undefined });
    expect(rest()?.zoom).toBeLessThanOrEqual(3);
    cleanup();
    const small = follow({ size: [4, 3], marks: [{ ...who, x: 1, y: 1, reach: undefined }] });
    expect(small.rest()).toEqual({ cx: 32, cy: 24, zoom: 4.5 });
  });

  it("shows the whole map for a change that needs that much", () => {
    const { rest, move, follows, press } = follow();
    move({ x: 58, y: 38 });
    settle();
    const whole = { cx: 480, cy: 320, zoom: 1 / 3 };
    expect([rest(), follows()]).toEqual([whole, "change"]);
    move({ x: 21 });
    settle();
    expect(rest()?.zoom).toBe(2.5);
    move({ x: 58, y: 38 });
    settle();
    // Nothing else rests that far out, so turned off it is the whole map that is followed.
    press(false);
    settle();
    expect([rest(), follows()]).toEqual([whole, "whole"]);
    move({ x: 21 });
    settle();
    expect([rest(), follows()]).toEqual([whole, "whole"]);
  });

  it("is turned off by hand, and goes back when it is pressed again", () => {
    const { rest, follows, wheel, press, move, canvas, zoom } = follow();
    const framed = rest();
    const ways = {
      pan: () => wheel({ deltaX: 40 }),
      pinch: () => wheel({ deltaY: -40, ctrlKey: true }),
      button: () => zoom(0.5),
      keys: () => fireEvent.keyDown(canvas, { key: "ArrowRight", shiftKey: true }),
      again: () => press(false),
    };
    for (const [way, go] of Object.entries(ways)) {
      go();
      letGo();
      const mine = rest();
      expect([way, follows()]).toEqual([way, "free"]);
      const before = dims.length;
      move({ x: 23 });
      settle();
      expect([way, rest(), dims.length]).toEqual([way, mine, before]);
      move({});
      press();
      settle();
      expect([way, follows(), rest()]).toEqual([way, "change", framed]);
    }
  });

  it("follows a new pick and a new version", () => {
    const { rest, show, store } = follow();
    const other = { ...mark("2", 6), reach: undefined };
    act(() => store.dispatch({ type: "pick", pick: { mapId: "deck", key: "people#2" } }));
    show({ look: lookOf(...SIZE, [who, other]), pickedKey: "people#2" });
    settle();
    expect(rest()).toMatchObject({ cx: 6.5 * 16, cy: 6.5 * 16 });
    show({ look: lookOf(...SIZE, [who, { ...other, x: 30 }]), pickedKey: "people#2", rev: 2 });
    settle();
    expect(rest()).toMatchObject({ cx: 30.5 * 16, cy: 6.5 * 16 });
    // Gone from it, so the map stays.
    const mine = rest();
    show({ look: lookOf(...SIZE, [who]), pickedKey: "people#2", rev: 3 });
    settle();
    expect(rest()).toEqual(mine);
  });

  it("keeps the old place in view after a save until its ghost has left", () => {
    const { rest, store, show, move } = follow();
    move({ x: 28 });
    settle();
    const both = rest();
    const saved = { key: PICK.key, as: 2 };
    act(() => store.dispatch({ type: "saved", edits: [], saved }));
    const at28 = { ...who, x: 28 };
    show({ look: lookOf(...SIZE, [at28]), sides: { now: at28, after: at28 }, pickedKey: PICK.key });
    for (let i = 0; i < 20; i++) frame();
    expect([fills.length > 0, rest()]).toEqual([true, both]);
    settle();
    expect(rest()).toEqual({ cx: 28.5 * 16, cy: 22.5 * 16, zoom: 2.5 });
  });

  it("uses the free part that shows the change largest, without a jump", () => {
    stubStageSize(640, 480);
    const wide = { x: 0, y: 0, w: 640, h: 130 };
    const high = { x: 440, y: 0, w: 200, h: 480 };
    const space = { current: { full: true, clear: [wide, high], covered: [] } };
    const { move, rest, wheel, stage } = follow({ space });
    const middle = () => {
      const { cx = 0, cy = 0, zoom = 0 } = rest() ?? {};
      return [Math.round(at().x + cx * zoom), Math.round(at().y + cy * zoom)];
    };
    // All they see is below them.
    expect(middle()).toEqual([540, 240]);
    const before = at();
    move({ x: 34, reach: undefined });
    frame();
    expect(Math.hypot(at().x - before.x, at().y - before.y)).toBeLessThan(90);
    settle();
    expect(middle()).toEqual([320, 65]);
    // Moved by hand it stays in that part, also when that is another size.
    wheel({ deltaX: 20 });
    letGo();
    space.current = { ...space.current, clear: [{ ...wide, h: 120 }, high] };
    act(() => stage().measure());
    settle();
    expect(middle()).toEqual([320, 60]);
    act(() => stage().follow(true));
    settle();
    expect(middle()).toEqual([540, 240]);
  });

  it("puts the whole map where that is largest once you zoom out to it", () => {
    stubStageSize(640, 480);
    const wide = { x: 0, y: 0, w: 640, h: 130 };
    const high = { x: 440, y: 0, w: 200, h: 480 };
    const space = { current: { full: true, clear: [wide, high], covered: [] } };
    const { move, rest, zoom, follows } = follow({ space });
    move({ x: 34, reach: undefined });
    settle();
    zoom(-3);
    settle();
    expect(follows()).toBe("whole");
    expect(at().x + at().w / 2).toBeCloseTo(540, 0);
    expect(rest()).toMatchObject({ cx: 480, cy: 320 });
  });

  it("keeps the whole map for the picked one's own button, when that is what a change needs", () => {
    const { rest, follows, move } = follow();
    move({ x: 59, y: 0, reach: undefined });
    settle();
    const whole = rest();
    expect(whole?.zoom).toBeLessThan(0.5);
    const buttons = [...document.querySelectorAll<HTMLElement>(".crt-map-mark")];
    act(() => buttons.find((one) => one.ariaLabel?.startsWith("Person 1"))?.focus());
    settle();
    expect([rest(), follows()]).toEqual([whole, "change"]);
  });

  it("shows whatever gets focus, and stops following if it has to move for that", () => {
    const { rest, follows } = follow({ marks: [who, mark("4", 21), mark("5", 50, 5)] });
    const framed = rest();
    const buttons = () => [...document.querySelectorAll<HTMLElement>(".crt-map-mark")];
    const focus = (name: string) =>
      act(() =>
        buttons()
          .find((one) => one.ariaLabel?.startsWith(name))
          ?.focus(),
      );
    focus("Person 4");
    expect([rest(), follows()]).toEqual([framed, "change"]);
    focus("Person 5");
    expect(follows()).toBe("free");
    expect(shows(rest(), ALL, { x: 50, y: 5 })).toBe(true);
  });

  it("is there at once with reduced motion", () => {
    document.documentElement.dataset.motion = "reduced";
    const { move, rest } = follow();
    move({ x: 28 });
    frame();
    expect(waiting.size).toBe(0);
    expect(at().w).toBe(SIZE[0] * 16 * (rest()?.zoom ?? 0));
    expect(dims.at(-1)?.by).toBeCloseTo(0.5, 1);
  });
});

describe("Picking on the stage", () => {
  it("clicks the square seen on screen, also while the camera moves", () => {
    const { canvas, onSquare, zoom } = open({ size: [8, 6] });
    const click = (clientX: number, clientY: number) => {
      fireEvent.click(canvas, { clientX, clientY });
      return onSquare.mock.lastCall?.slice(0, 2);
    };
    // Drawn at 32,24 with squares of 32.
    expect(click(33, 25)).toEqual([0, 0]);
    expect(click(31, 25)).toEqual([-1, 0]);
    zoom(4);
    for (let i = 0; i < 8; i++) frame();
    const { x, y, w } = at();
    const size = w / 8;
    expect(size).toBeGreaterThan(40);
    expect(size).toBeLessThan(90);
    expect(click(x + size * 1.9, y + size * 1.9)).toEqual([1, 1]);
  });

  it("clears the pick with Escape, and leaves the plain arrow keys alone", () => {
    const { canvas, onPick, show } = open();
    expect(fireEvent.keyDown(canvas, { key: "Escape" })).toBe(true);
    show({ pickedKey: "people#1" });
    for (const place of [canvas, theButtons()[1] as HTMLElement]) {
      expect(fireEvent.keyDown(place, { key: "ArrowDown" })).toBe(true);
      expect(onPick).not.toHaveBeenCalled();
      // Used here, so it must not also stop the agent.
      expect(fireEvent.keyDown(place, { key: "Escape" })).toBe(false);
      expect(onPick).toHaveBeenLastCalledWith(null);
      onPick.mockClear();
    }
  });
});

/** The buttons over the map, in the order Tab reaches them. */
const theButtons = () => [...document.querySelectorAll<HTMLElement>(".crt-map-mark")];
const names = () => theButtons().map((button) => button.getAttribute("aria-label"));

describe("Reaching the marks with Tab", () => {
  const door: MapMark = { ...mark("d", 5, 2), kind: "door", name: "Door", record: undefined };

  it("reaches every person and mark with Tab, in reading order", () => {
    const { canvas, onPick } = open({ marks: [mark("1", 7, 9), mark("2", 30, 2), door] });
    expect(names()).toEqual([
      "Door, 5 across, 2 down",
      "Person 2, 30 across, 2 down",
      "Person 1, 7 across, 9 down",
    ]);
    for (const button of theButtons()) {
      expect([button.tagName, button.tabIndex]).toEqual(["BUTTON", 0]);
      // After the map itself, so its name is heard first.
      expect(canvas.compareDocumentPosition(button)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    }
    // A real button, so the browser turns Enter and Space into a click.
    fireEvent.click(theButtons()[0] as HTMLElement);
    expect(onPick).toHaveBeenLastCalledWith(door);
  });

  it("reaches both people on one square with Tab", () => {
    const [one, two] = [mark("1", 4), mark("2", 4)];
    const { onPick, show } = open({ marks: [one, two] });
    expect(names()).toEqual(["Person 1, 4 across, 4 down", "Person 2, 4 across, 4 down"]);
    fireEvent.click(theButtons()[1] as HTMLElement);
    expect(onPick).toHaveBeenLastCalledWith(two);
    show({ pickedKey: "people#2" });
    expect(theButtons().map((button) => button.getAttribute("aria-pressed"))).toEqual([
      "false",
      "true",
    ]);
  });

  it("brings what gets focus into view with a ring around it, without picking it", () => {
    const { onPick, rest, zoom } = open({ marks: [mark("1", 20, 15), mark("2", 39, 29)] });
    zoom(1.5);
    settle();
    const [near, far] = theButtons() as [HTMLElement, HTMLElement];
    const before = rest();
    rings = 0;
    act(() => near.focus());
    expect(settle()).toBeLessThanOrEqual(1);
    expect(rest()).toBe(before);
    expect(rings).toBeGreaterThan(0);
    act(() => far.focus());
    // In the corner of the map, and a little past it for the ring.
    expect(rest()).toEqual({ cx: 564, cy: 424, zoom: 2 });
    expect(settle()).toBeGreaterThan(10);
    expect(waiting.size).toBe(0);
    expect(onPick).not.toHaveBeenCalled();
    act(() => far.blur());
    rings = 0;
    settle();
    expect(rings).toBe(0);
  });

  it("rings nobody once what had focus is gone, also when it is back later", () => {
    const { show } = open();
    act(() => theButtons()[0]?.focus());
    settle();
    expect(rings).toBeGreaterThan(0);
    for (const look of [null, lookOf(40, 30, MARKS)]) {
      show({ look });
      rings = 0;
      settle();
      expect(rings).toBe(0);
    }
  });

  it("stays where you moved it when the window comes back to the front", () => {
    const { rest, zoom, canvas } = open({ marks: [mark("1", 0), mark("2", 39, 29)] });
    zoom(1.5);
    const [first] = theButtons() as [HTMLElement];
    act(() => first.focus());
    for (let i = 0; i < 4; i++) fireEvent.keyDown(first, { key: "ArrowRight", shiftKey: true });
    const mine = rest();
    expect(mine?.cx).toBe(236);
    // The window leaves and returns, and the button keeps its focus through both.
    fireEvent.blur(first);
    fireEvent.focus(first);
    expect(rest()).toBe(mine);
    expect(canvas.isConnected).toBe(true);
  });

  it("keeps the buttons over their squares as the camera moves, without telling React", () => {
    const { wheel, zoom, store } = open();
    zoom(1.5);
    settle();
    const layer = theButtons()[0]?.parentElement as HTMLElement;
    const place = () => {
      const [x, y, scale] = layer.style.transform.match(/-?[\d.]+/g)?.map(Number) ?? [];
      return { x, y, w: (scale ?? 0) * 640 };
    };
    const { x, y, w } = at();
    expect(place()).toEqual({ x, y, w });
    const heard = vi.fn();
    let before = store.getSnapshot();
    store.subscribe(() => {
      if (store.getSnapshot() !== before) heard();
      before = store.getSnapshot();
    });
    wheel({ deltaX: 40 });
    frame();
    expect(place().x).toBe(at().x);
    expect(at().x).toBe(x - 40);
    wheel({ deltaY: -12, ctrlKey: true, clientX: 100, clientY: 80 });
    frame();
    expect(at().w).toBeGreaterThan(w);
    expect(place().w).toBeCloseTo(at().w, 6);
    expect(place().x).toBeCloseTo(at().x, 6);
    expect(heard).not.toHaveBeenCalled();
    letGo();
    zoom(1);
    settle();
    expect(place()).toEqual({ x: at().x, y: at().y, w: at().w });
    expect([layer.children[1]].map((b) => (b as HTMLElement).style.left)).toEqual(["16px"]);
  });

  it("keeps focus on someone who moves to another place in the order", () => {
    const { show } = open({ marks: [mark("1", 0), mark("2", 1), mark("3", 2)] });
    const first = theButtons()[0] as HTMLElement;
    act(() => first.focus());
    show({ look: lookOf(40, 30, [mark("1", 9), mark("2", 1), mark("3", 2)]) });
    expect(names()[2]).toBe("Person 1, 9 across, 9 down");
    expect(document.activeElement).toBe(theButtons()[2]);
    expect(theButtons()[2]).toBe(first);
  });
});

describe("Sprites on the stage", () => {
  const looks = (id: string, x: number, picture: number, set = "walkers"): MapMark => ({
    ...mark(id, x),
    picture: { set, id: picture, label: "Porter", field: "look" },
  });
  const widths = () => copies.map(({ from }) => from.width);
  /** Lets replies in, then draws what they changed. */
  const arrive = async () => {
    await act(async () => {
      for (let i = 0; i < 12; i++) await Promise.resolve();
    });
    const before = frames;
    settle();
    return frames - before;
  };

  it("reads each set together and each picture once, and then redraws the map once", async () => {
    const { client, pictures } = pictureClient((id) => id);
    const marks = [looks("1", 0, 5), looks("2", 1, 3), looks("3", 2, 5), looks("4", 3, 7, "crew")];
    const { zoom } = open({ client, marks });
    settle();
    expect(widths()).toEqual([]);
    expect(await arrive()).toBe(1);
    expect(widths()).toEqual([5, 3, 5, 7]);
    expect(pictures.mock.calls.map(([{ set, ids, rev }]) => [set, ids, rev])).toEqual([
      ["walkers", [3, 5], 1],
      ["crew", [7], 1],
    ]);
    const decoded = painted;
    zoom(1);
    expect(settle()).toBeGreaterThan(10);
    expect(painted).toBe(decoded);
    expect(await arrive()).toBe(0);
  });

  it("draws everyone else when one picture or one set can't be read", async () => {
    const { client, pictures } = pictureClient((id) => (id === 3 ? 0 : id));
    const reply = pictures.getMockImplementation();
    pictures.mockImplementation(async (params) => {
      if (params.set === "crew") throw { code: "CODEC", message: "damaged" };
      return reply?.(params) ?? pictureReply([]);
    });
    const marks = [looks("1", 0, 5), looks("2", 1, 3), looks("3", 2, 6), looks("4", 3, 7, "crew")];
    open({ client, marks });
    await arrive();
    expect(widths()).toEqual([5, 6]);
    expect(theButtons()).toHaveLength(4);
  });

  it("keeps the old sprites until a new version's are in, also for someone who looks different", async () => {
    const { client, pictures } = pictureClient((id, rev) => id + rev);
    const { show } = open({ client, marks: [looks("1", 0, 3), looks("2", 1, 5)] });
    await arrive();
    expect(widths()).toEqual([4, 6]);
    let reply = (_: ArrayBuffer) => {};
    pictures.mockReturnValueOnce(
      new Promise((resolve) => {
        reply = resolve;
      }),
    );
    const look = lookOf(40, 30, [looks("1", 4, 9), looks("2", 1, 5), looks("3", 6, 8)]);
    show({ rev: 2, look });
    await arrive();
    // Back to front. Someone new has no old sprite, so a plain marker stands in.
    expect(widths()).toEqual([6, 4]);
    reply(pictureReply([5, 8, 9].map((id) => id + 2)));
    expect(await arrive()).toBe(1);
    expect(widths()).toEqual([7, 11, 10]);
    // One that can't be read in a newer version doesn't keep its old sprite.
    pictures.mockRejectedValueOnce({ code: "CODEC", message: "damaged" });
    show({ rev: 3, look });
    await arrive();
    expect(widths()).toEqual([]);
  });

  /** Sprites 16 wide and as tall as the number of their picture. */
  const tallClient = () => {
    const { client } = pictureClient(() => 1);
    const pictures = async ({ ids }: { ids: readonly number[] }) =>
      new Uint8Array(ids.flatMap((id) => [16, 0, id, 0, ...new Array<number>(16 * id * 4).fill(9)]))
        .buffer;
    return { ...client, pictures };
  };

  it("finds who is painted under a click, also by their head", async () => {
    const [front, behind] = [looks("1", 5, 32), { ...looks("2", 5, 32), y: 4 }];
    const { canvas, onSquare, zoom, show } = open({ client: tallClient(), marks: [front, behind] });
    await arrive();
    zoom(1.5);
    settle();
    const click = (x: number, y: number) => {
      const { x: left, y: top } = at();
      fireEvent.click(canvas, { clientX: left + x * 32, clientY: top + y * 32 });
      const [atX, atY, under] = onSquare.mock.lastCall as [number, number, MapMark[]];
      return [atX, atY, under.map(({ name }) => name)];
    };
    expect(click(5.5, 3.5)).toEqual([5, 3, ["Person 2"]]);
    expect(click(5.5, 4.5)).toEqual([5, 4, ["Person 1", "Person 2"]]);
    // Whoever is picked is painted over the rest, but clicks still go round in one order.
    show({ pickedKey: "people#2" });
    expect(click(5.5, 4.5)).toEqual([5, 4, ["Person 1", "Person 2"]]);
  });

  it("brings a whole sprite into view with room for its rings, but doesn't move for a late one", async () => {
    const above = { ...looks("1", 20, 48), y: 10 };
    const { stage, rest, zoom, wheel } = open({ client: tallClient(), marks: [above] });
    zoom(2.5);
    for (let i = 0; i < 9; i++) wheel({ deltaY: 900 });
    letGo();
    act(() => stage().reveal(above));
    // Its square is 160 from the top, and nothing more is known yet.
    const top = () => (rest()?.cy ?? 0) - 40;
    expect(top()).toBeLessThan(160);
    expect(top()).toBeGreaterThan(150);
    const before = rest();
    await arrive();
    expect(copies).toHaveLength(1);
    expect(rest()).toBe(before);
    act(() => stage().reveal(above));
    // Three squares tall, so its head is at 128.
    expect(top()).toBeLessThan(128);
    expect(top()).toBeGreaterThan(118);
  });

  it("keeps a head at the edge in view through a pan, a new size, and leaving and coming back", async () => {
    const client = tallClient();
    const top = { ...looks("1", 20, 32), y: 0 };
    const { stage, rest, zoom, wheel, store, unmount } = open({ client, marks: [top] });
    await arrive();
    zoom(2);
    act(() => stage().reveal(top));
    // 48 of the map's pixels are half of the space, and the head and its rings need 19.2 above it.
    expect(rest()?.cy).toBeCloseTo(48 - 19.2, 9);
    const { cx = 0, cy } = rest() ?? {};
    wheel({ deltaX: 5 });
    letGo();
    expect(rest()).toEqual({ cx: cx + 2, cy, zoom: 2.5 });
    act(() => {
      for (const tell of resize) tell();
    });
    expect(rest()?.cy).toBe(cy);
    unmount();
    // Read again, so nobody knows yet how tall they are.
    const back = open({ client: tallClient(), marks: [top], store });
    expect(back.rest()?.cy).toBe(cy);
    await arrive();
    back.unmount();
    // Also when the marks are only read after the map.
    const late = open({ client, marks: [top], store, look: null });
    act(() => {
      for (const tell of resize) tell();
    });
    expect(late.rest()?.cy).toBe(cy);
    // Further up there is nothing. The keys reach as far.
    late.show({});
    await arrive();
    fireEvent.keyDown(late.canvas, { key: "ArrowDown", shiftKey: true });
    for (let i = 0; i < 2; i++) fireEvent.keyDown(late.canvas, { key: "ArrowUp", shiftKey: true });
    expect(late.rest()?.cy).toBeCloseTo(cy ?? 0, 9);
    late.wheel({ deltaY: -900 });
    letGo();
    expect(late.rest()?.cy).toBeCloseTo(cy ?? 0, 9);
  });

  it("reads the look it suggests, and leaves room for it past the map's edge", async () => {
    const who = { ...looks("1", 20, 16), y: 10 };
    const { show, zoom, wheel, rest } = open({ client: tallClient(), marks: [who] });
    await arrive();
    zoom(2);
    const up = () => {
      for (let i = 0; i < 9; i++) wheel({ deltaY: -900 });
      letGo();
      return rest()?.cy ?? 0;
    };
    const before = up();
    const tall = { ...looks("1", 20, 32), y: 0 };
    const from = { x: 20, y: 10 };
    const to = { x: 20, y: 0 };
    const moved = {
      ...{ proposalId: "a", key: markKey(who), person: "" },
      isTheirs: true,
      room: null,
    };
    show({
      suggested: [{ ...moved, from, to, mark: tall }],
    });
    await arrive();
    expect(copies.map(({ from }) => from.height).sort()).toEqual([16, 32]);
    expect(up()).toBeLessThan(before - 10);
  });

  /** Scrolls up until nothing moves, and says where that is. */
  const upFrom = ({ wheel, rest }: ReturnType<typeof open>) => {
    for (let i = 0; i < 9; i++) wheel({ deltaY: -900 });
    letGo();
    return rest()?.cy;
  };

  it("leaves room past the map only while its marks load, not when they can't be read", () => {
    const view = open({ look: null });
    view.zoom(1.5);
    // At 2x, half of the space is 60 of the map's own pixels.
    expect(upFrom(view)).toBe(60 - 64);
    view.show({ look: null, unread: true });
    expect(view.rest()?.cy).toBe(60);
    expect(upFrom(view)).toBe(60);
  });

  it("takes that room back when nobody turns out to stand there, but not from under a hand", () => {
    const view = open({ look: null, marks: [mark("1", 20, 15)] });
    view.zoom(1.5);
    upFrom(view);
    view.show({});
    expect(view.rest()?.cy).toBe(60);
    view.show({ look: null });
    upFrom(view);
    view.wheel({ deltaX: 4 });
    const held = document.querySelector<HTMLElement>(".crt-map-marks")?.style.transform;
    view.show({});
    expect(document.querySelector<HTMLElement>(".crt-map-marks")?.style.transform).toBe(held);
    letGo();
    expect(view.rest()?.cy).toBe(60);
  });

  it("leaves no room for a sprite that can't be read", async () => {
    const { client, pictures } = pictureClient((id) => id);
    let fail = () => {};
    pictures.mockReturnValueOnce(
      new Promise((_, reject) => {
        fail = () => reject({ code: "CODEC", message: "damaged" });
      }),
    );
    const view = open({ client, marks: [{ ...looks("1", 20, 5), y: 0 }] });
    await arrive();
    view.zoom(1.5);
    // The most a sprite may reach past the top, and 4 for its rings.
    expect(upFrom(view)).toBe(60 - 48 - 4);
    fail();
    await arrive();
    expect(view.rest()?.cy).toBe(60 - 4);
    expect(upFrom(view)).toBe(60 - 4);
  });

  it("never moves the whole map for someone, and puts it back when it is off its place", async () => {
    for (const size of [
      [100, 100],
      [40, 30],
    ] as const) {
      const [right, bottom] = [size[0] - 1, size[1] - 1];
      const marks = [
        [0, 0],
        [right, 0],
        [0, bottom],
        [right, bottom],
      ].map(([x = 0, y = 0], i) => ({
        ...looks(`${i}`, x, 32),
        y,
      }));
      const { stage, rest, store, zoom } = open({ client: tallClient(), size, marks });
      await arrive();
      const whole = rest();
      for (const each of marks) act(() => stage().reveal(each));
      for (const button of theButtons()) act(() => button.focus());
      expect(rest()).toBe(whole);
      expect(store.getSnapshot().follow).toBe("whole");
      // However it got there.
      zoom(1);
      act(() => store.dispatch({ type: "follow", follow: "whole" }));
      act(() => stage().follow(false));
      expect(store.getSnapshot()).toMatchObject({ follow: "whole", camera: whole });
      cleanup();
    }
  });

  it("shows sprites at once when you come back to a map", async () => {
    const { client } = pictureClient((id) => id);
    const marks = [looks("1", 0, 5)];
    const first = open({ client, marks });
    await arrive();
    first.unmount();
    copies = [];
    open({ client, marks, store: first.store });
    expect(widths()).toEqual([5]);
  });
});

describe("Moving someone on the stage", () => {
  const u8 = (value: number) => ({ kind: "u8", value }) as const;
  /** Person 1 stands on 20, 15, in the middle of the map. */
  const PEOPLE = [mark("1", 20, 15), mark("2", 5, 5)];
  const place = (more: Partial<Place> = {}): Place => ({
    rev: 1,
    ref: { schema_id: "people", id: "1" },
    x: { field: "x", base: u8(20), min: 0, max: 39 },
    y: { field: "y", base: u8(15), min: 0, max: 29 },
    locked: false,
    ...more,
  });
  /** At 2x, with Person 1 picked and ready to be moved. A square is 32 wide. */
  function ready(options: Options = {}, value: Place | null | undefined = place()) {
    const canMove = (mark: MapMark) => mark.kind === "person";
    const store = createMapStore();
    const pick = { mapId: "deck", key: "people#1" };
    store.dispatch({ type: "pick", pick });
    store.dispatch({ type: "place", key: pick.key, place: value });
    const all = { marks: PEOPLE, picks: true, canMove, store, pickedKey: "people#1", ...options };
    const stage = open(all);
    stage.zoom(1.5);
    settle();
    stage.onPick.mockClear();
    return stage;
  }
  /** The middle of a square, on the canvas. */
  const on = (x: number, y: number) => {
    const size = at().w / 40;
    return { clientX: at().x + (x + 0.5) * size, clientY: at().y + (y + 0.5) * size };
  };
  const press = (canvas: Element, x: number, y: number) =>
    fireEvent.pointerDown(canvas, { pointerId: 1, ...on(x, y) });
  const move = (canvas: Element, x: number, y: number) =>
    fireEvent.pointerMove(canvas, { pointerId: 1, buttons: 1, ...on(x, y) });
  /** What a browser sends when the button goes up. */
  const release = (canvas: Element, x: number, y: number) => {
    fireEvent.pointerUp(canvas, { pointerId: 1, ...on(x, y) });
    fireEvent.lostPointerCapture(canvas, { pointerId: 1 });
    fireEvent.click(canvas, on(x, y));
  };
  const dragOf = (store: MapStore) => store.getSnapshot().drag?.to;
  const draftOf = (store: MapStore) => store.getSnapshot().draft[0]?.fields;

  it("picks, and does not move, on a press of less than 4 px", () => {
    const { canvas, store, onSquare } = ready();
    const { clientX, clientY } = on(20, 15);
    fireEvent.pointerDown(canvas, { pointerId: 1, clientX: clientX + 15, clientY });
    // Onto the next square, but not far enough to mean it.
    fireEvent.pointerMove(canvas, { pointerId: 1, buttons: 1, clientX: clientX + 18, clientY });
    expect(dragOf(store)).toBeUndefined();
    const end = { pointerId: 1, clientX: clientX + 18, clientY };
    fireEvent.pointerUp(canvas, end);
    fireEvent.click(canvas, end);
    expect(onSquare).toHaveBeenCalledTimes(1);
    expect(draftOf(store)).toBeUndefined();
    fireEvent.pointerDown(canvas, { pointerId: 1, clientX: clientX + 15, clientY });
    fireEvent.pointerMove(canvas, { pointerId: 1, buttons: 1, clientX: clientX + 19, clientY });
    expect(dragOf(store)).toEqual({ x: 21, y: 15 });
  });

  it("moves whoever is pressed square by square, and is no click at the end", () => {
    const { canvas, store, onSquare, rest } = ready();
    const before = rest();
    press(canvas, 20, 15);
    move(canvas, 22, 15);
    expect(dragOf(store)).toEqual({ x: 22, y: 15 });
    move(canvas, 23, 17);
    const held = store.getSnapshot();
    fireEvent.pointerMove(canvas, { pointerId: 1, buttons: 1, ...on(23.2, 17.2) });
    expect(store.getSnapshot()).toBe(held);
    release(canvas, 23, 17);
    expect([draftOf(store), dragOf(store)]).toEqual([{ x: u8(23), y: u8(17) }, undefined]);
    expect(onSquare).not.toHaveBeenCalled();
    settle();
    expect(rest()).toBe(before);
    // The next click is one again.
    press(canvas, 1, 1);
    release(canvas, 1, 1);
    expect(onSquare).toHaveBeenCalledTimes(1);
  });

  it("keeps the person under the pointer when the map zooms or pans during a drag", () => {
    const { canvas, store, wheel } = ready();
    press(canvas, 20, 15);
    move(canvas, 21, 15);
    const pointer = on(21, 15);
    const under = () => {
      const size = at().w / 40;
      return {
        x: Math.floor((pointer.clientX - at().x) / size),
        y: Math.floor((pointer.clientY - at().y) / size),
      };
    };
    wheel({ deltaX: 70, deltaY: 40 });
    frame();
    expect(under()).toEqual({ x: 23, y: 16 });
    expect(dragOf(store)).toEqual(under());
    for (let i = 0; i < 4; i++) {
      wheel({ deltaY: 20, ctrlKey: true, clientX: 300, clientY: 200 });
      frame();
      expect(dragOf(store)).toEqual(under());
    }
    const pinched = dragOf(store);
    expect(pinched).not.toEqual({ x: 23, y: 16 });
    letGo();
    expect(dragOf(store)).toEqual(under());
    fireEvent.pointerUp(canvas, { pointerId: 1, ...pointer });
    expect(store.getSnapshot().drag).toBeNull();
    expect(draftOf(store)).toEqual({ y: u8(under().y) });
    expect(under().x).toBe(20);
  });

  it("can't be dragged off the map", () => {
    const { canvas, store, wheel } = ready();
    press(canvas, 20, 15);
    for (let i = 0; i < 9; i++) wheel({ deltaX: -900, deltaY: -900 });
    frame();
    // Beyond the stage they stay at its edge, where you can still see them.
    fireEvent.pointerMove(canvas, { pointerId: 1, buttons: 1, clientX: -4000, clientY: -4000 });
    expect(dragOf(store)).toEqual({ x: 0, y: 0 });
    fireEvent.pointerMove(canvas, { pointerId: 1, buttons: 1, clientX: 4000, clientY: 4000 });
    const { x = 0, y = 0 } = dragOf(store) ?? {};
    expect([x, y]).toEqual([9, 7]);
  });

  it.each<[string, (canvas: Element) => void]>([
    ["the pointer is lost", (canvas) => fireEvent.lostPointerCapture(canvas, { pointerId: 1 })],
    [
      "the browser takes the pointer",
      (canvas) => fireEvent.pointerCancel(canvas, { pointerId: 1 }),
    ],
    ["the window loses the focus", () => fireEvent.blur(window)],
  ])("cancels a drag when %s", (_when, lose) => {
    const { canvas, store, onSquare } = ready();
    press(canvas, 20, 15);
    move(canvas, 22, 15);
    lose(canvas);
    expect(dragOf(store)).toBeUndefined();
    // The same press doesn't start another, and is no click.
    move(canvas, 25, 15);
    release(canvas, 25, 15);
    expect([dragOf(store), draftOf(store)]).toEqual([undefined, undefined]);
    expect(onSquare).not.toHaveBeenCalled();
  });

  it("does nothing with an arrow key during a drag, and pans with Shift under the pointer", () => {
    const { canvas, store, rest, wheel } = ready();
    press(canvas, 20, 15);
    move(canvas, 21, 15);
    const pointer = on(21, 15);
    const under = () => Math.floor((pointer.clientX - at().x) / (at().w / 40));
    // Away from where they stood, which is where a key would bring the map back to.
    wheel({ deltaX: 320 });
    letGo();
    settle();
    const [held, mine] = [store.getSnapshot(), rest()];
    expect(dragOf(store)?.x).toBe(31);
    expect(fireEvent.keyDown(canvas, { key: "ArrowRight" })).toBe(false);
    settle();
    expect([rest(), store.getSnapshot()]).toEqual([mine, held]);
    fireEvent.keyDown(canvas, { key: "ArrowLeft", shiftKey: true });
    settle();
    expect(rest()).not.toBe(mine);
    expect(dragOf(store)?.x).toBe(under());
    expect(under()).toBeLessThan(31);
  });

  it("ends a press with Escape before it has moved, and still clears the pick", () => {
    const { canvas, store, onPick, onSquare } = ready();
    press(canvas, 20, 15);
    fireEvent.keyDown(canvas, { key: "Escape" });
    expect(onPick).toHaveBeenCalledExactlyOnceWith(null);
    move(canvas, 23, 15);
    release(canvas, 23, 15);
    expect([dragOf(store), draftOf(store)]).toEqual([undefined, undefined]);
    expect(onPick).toHaveBeenCalledTimes(1);
    expect(onSquare).not.toHaveBeenCalled();
  });

  it("drags nobody once the button is up, though nobody said so", () => {
    const { canvas, store } = ready();
    const hover = (x: number) =>
      fireEvent.pointerMove(canvas, { pointerId: 1, buttons: 0, ...on(x, 15) });
    press(canvas, 20, 15);
    hover(23);
    expect(dragOf(store)).toBeUndefined();
    press(canvas, 20, 15);
    move(canvas, 22, 15);
    hover(23);
    move(canvas, 24, 15);
    expect([dragOf(store), draftOf(store)]).toEqual([undefined, undefined]);
  });

  it.each([
    ["the right button", { button: 2, buttons: 2 }],
    ["Ctrl, which opens a menu", { ctrlKey: true, buttons: 1 }],
  ])("drags nobody with %s", (_with, how) => {
    const { canvas, store, onSquare } = ready();
    fireEvent.pointerDown(canvas, { pointerId: 1, ...on(20, 15), ...how });
    fireEvent.pointerMove(canvas, { pointerId: 1, ...on(23, 15), ...how });
    expect(dragOf(store)).toBeUndefined();
    fireEvent.click(canvas, on(20, 15));
    expect(onSquare).toHaveBeenCalledTimes(1);
  });

  it("picks with Ctrl held, but nobody where a press ends that began elsewhere", () => {
    const { canvas, onSquare } = ready();
    const start = on(20, 15);
    const clickAt = (away: number) => {
      const end = { ...start, clientX: start.clientX + away, ctrlKey: true };
      fireEvent.pointerDown(canvas, { pointerId: 1, ...start, ctrlKey: true });
      fireEvent.pointerUp(canvas, { pointerId: 1, ...end });
      fireEvent.click(canvas, end);
      return onSquare.mock.calls.length;
    };
    expect([clickAt(0), clickAt(3), clickAt(4), clickAt(160)]).toEqual([1, 2, 2, 2]);
    // What comes after is a click of its own.
    press(canvas, 5, 5);
    release(canvas, 5, 5);
    expect(onSquare).toHaveBeenCalledTimes(3);
  });

  it("is no click when the pointer was lost before it moved", () => {
    const { canvas, onSquare } = ready();
    press(canvas, 20, 15);
    fireEvent.pointerCancel(canvas, { pointerId: 1 });
    fireEvent.click(canvas, on(20, 15));
    expect(onSquare).not.toHaveBeenCalled();
  });

  it("keeps hold of the pointer outside the map", () => {
    const { canvas } = ready();
    const capture = vi.fn();
    Object.assign(canvas, { setPointerCapture: capture });
    press(canvas, 20, 15);
    expect(capture).toHaveBeenCalledExactlyOnceWith(1);
  });

  it("drags as far as the canvas goes, also under what floats on it", () => {
    const clear = { x: 0, y: 0, w: 160, h: 120 };
    const { canvas, store } = ready({ space: { current: filled(clear) } });
    const { x = 0 } = dragOf(store) ?? {};
    press(canvas, 20, 15);
    fireEvent.pointerMove(canvas, { pointerId: 1, buttons: 1, clientX: 150, clientY: 60 });
    const near = dragOf(store)?.x ?? x;
    fireEvent.pointerMove(canvas, { pointerId: 1, buttons: 1, clientX: 300, clientY: 60 });
    expect(dragOf(store)?.x).toBeGreaterThan(near + 3);
    fireEvent.pointerMove(canvas, { pointerId: 1, buttons: 1, clientX: 150, clientY: 110 });
    const low = dragOf(store)?.y ?? 0;
    fireEvent.pointerMove(canvas, { pointerId: 1, buttons: 1, clientX: 150, clientY: 220 });
    expect(dragOf(store)?.y).toBeGreaterThan(low + 2);
  });

  it("goes on with a drag when a second finger comes and goes", () => {
    const { canvas, store } = ready();
    press(canvas, 20, 15);
    move(canvas, 22, 15);
    fireEvent.pointerDown(canvas, { pointerId: 2, ...on(24, 18) });
    fireEvent.pointerMove(canvas, { pointerId: 2, buttons: 1, ...on(26, 18) });
    fireEvent.pointerUp(canvas, { pointerId: 2, ...on(26, 18) });
    expect(dragOf(store)).toEqual({ x: 22, y: 15 });
    release(canvas, 23, 15);
    expect(draftOf(store)).toEqual({ x: u8(23) });
  });

  it("puts them back when a second finger comes to zoom", () => {
    const { canvas, store } = ready();
    const finger = (pointerId: number, x: number) => ({
      ...{ pointerId, buttons: 1, pointerType: "touch", ...on(x, 15) },
    });
    fireEvent.pointerDown(canvas, finger(1, 20));
    fireEvent.pointerMove(canvas, finger(1, 22));
    expect(dragOf(store)).toEqual({ x: 22, y: 15 });
    fireEvent.pointerDown(canvas, finger(2, 24));
    fireEvent.pointerMove(canvas, finger(2, 27));
    fireEvent.pointerMove(canvas, finger(1, 21));
    for (const id of [1, 2]) fireEvent.pointerUp(canvas, { ...finger(id, 21), buttons: 0 });
    expect([dragOf(store), draftOf(store)]).toEqual([undefined, undefined]);
  });

  it("ends the drag when the map closes or has no size any more", () => {
    const { canvas, store, unmount } = ready();
    const start = () => {
      press(canvas, 20, 15);
      move(canvas, 22, 15);
      expect(dragOf(store)).toEqual({ x: 22, y: 15 });
    };
    start();
    stubStageSize(0, 0);
    act(() => {
      for (const tell of resize) tell();
    });
    expect(dragOf(store)).toBeUndefined();
    fireEvent.pointerUp(canvas, { pointerId: 1 });
    stubStageSize(320, 240);
    start();
    unmount();
    expect([dragOf(store), draftOf(store)]).toEqual([undefined, undefined]);
  });

  it("Escape cancels a drag, and does nothing else while it is held", () => {
    const { canvas, store, onPick } = ready();
    const heard = vi.fn();
    document.addEventListener("keydown", heard);
    press(canvas, 20, 15);
    move(canvas, 22, 15);
    expect(document.activeElement).toBe(canvas);
    expect(fireEvent.keyDown(canvas, { key: "Escape" })).toBe(false);
    expect(heard).not.toHaveBeenCalled();
    fireEvent.keyDown(canvas, { key: "Escape", repeat: true });
    move(canvas, 25, 15);
    release(canvas, 25, 15);
    fireEvent.keyDown(canvas, { key: "Escape", repeat: true });
    expect(heard).not.toHaveBeenCalled();
    document.removeEventListener("keydown", heard);
    expect(onPick).not.toHaveBeenCalled();
    expect([dragOf(store), draftOf(store)]).toEqual([undefined, undefined]);
    // With nothing dragged it is for the pick again.
    fireEvent.keyDown(canvas, { key: "Escape" });
    expect(onPick).toHaveBeenLastCalledWith(null);
  });

  it("drags whoever is painted on top, which is the picked one of two on a square", () => {
    const [one, two] = [mark("1", 20, 15), mark("2", 20, 15)];
    const top = ready({ marks: [one, two], pickedKey: null }, undefined);
    press(top.canvas, 20, 15);
    move(top.canvas, 21, 15);
    expect(top.store.getSnapshot().drag?.key).toBe("people#1");
    top.unmount();
    const store = createMapStore();
    store.dispatch({ type: "pick", pick: { mapId: "deck", key: "people#2" } });
    const below = ready({ marks: [one, two], pickedKey: "people#2", store });
    press(below.canvas, 20, 15);
    move(below.canvas, 21, 15);
    expect(store.getSnapshot().drag?.key).toBe("people#2");
    expect(below.onPick).not.toHaveBeenCalled();
  });

  it("picks someone else before they are moved, and starts no drag if that has to be asked", () => {
    const marks = [mark("1", 20, 15), mark("2", 18, 13)];
    const { canvas, store, onPick } = ready({ marks });
    press(canvas, 18, 13);
    expect(onPick).not.toHaveBeenCalled();
    move(canvas, 20, 13);
    expect(onPick).toHaveBeenCalledExactlyOnceWith(marks[1]);
    expect(store.getSnapshot().drag).toMatchObject({ key: "people#2", to: { x: 20, y: 13 } });
    cleanup();
    const asked = ready({ picks: false, marks });
    press(asked.canvas, 18, 13);
    move(asked.canvas, 20, 13);
    move(asked.canvas, 22, 13);
    release(asked.canvas, 22, 13);
    expect(asked.onPick).toHaveBeenCalledTimes(1);
    expect([dragOf(asked.store), asked.onSquare.mock.calls]).toEqual([undefined, []]);
  });

  it("can't drag a door or a sign", () => {
    const signs = (["door", "sign"] as const).map((kind, i) => ({
      ...mark("9", 20 + i, 15),
      kind,
      record: undefined,
    }));
    const { canvas, store, onPick } = ready({ marks: signs, pickedKey: null });
    for (const { x } of signs) {
      press(canvas, x, 15);
      move(canvas, x + 1, 15);
      release(canvas, x + 1, 15);
    }
    expect([onPick.mock.calls, store.getSnapshot().drag, draftOf(store)]).toEqual([
      [],
      null,
      undefined,
    ]);
  });

  it("pans where there is nobody to move, and with someone who can't be", () => {
    const { canvas, store, rest } = ready({}, place({ locked: true }));
    const pull = (x: number, y: number) => {
      const from = { ...at() };
      const start = on(x, y);
      fireEvent.pointerDown(canvas, { pointerId: 1, ...start });
      const end = { pointerId: 1, clientX: start.clientX + 50, clientY: start.clientY + 20 };
      fireEvent.pointerMove(canvas, { ...end, buttons: 1 });
      frame();
      expect(at()).toMatchObject({ x: from.x + 50, y: from.y + 20 });
      fireEvent.pointerUp(canvas, end);
      fireEvent.click(canvas, end);
      letGo();
    };
    const zoomed = rest()?.zoom;
    pull(18, 13);
    pull(20, 15);
    expect(rest()?.zoom).toBe(zoomed);
    expect(store.getSnapshot().drag).toBeNull();
  });

  it("keeps someone who is held by the head where they are held", async () => {
    // 16 by 32, so that the head is on the square above.
    const dots = new Uint8Array(4 + 16 * 32 * 4).fill(255);
    dots.set([16, 0, 32, 0]);
    const client = { ...pictureClient(() => 1).client, pictures: async () => dots.buffer };
    const picture = { set: "crew", id: 1, label: "Porter", field: null };
    const { canvas, store } = ready({ marks: [{ ...mark("1", 20, 15), picture }], client });
    await act(() => vi.advanceTimersByTimeAsync(20));
    settle();
    press(canvas, 20, 14);
    move(canvas, 21, 14);
    expect(dragOf(store)).toEqual({ x: 21, y: 15 });
    release(canvas, 22, 16);
    expect(draftOf(store)).toEqual({ x: u8(22), y: u8(17) });
  });

  it("walks to each square, and is there at once with reduced motion", async () => {
    const { client } = pictureClient((id) => id);
    const picture = { set: "crew", id: 1, label: "Porter", field: null };
    const marks = [{ ...mark("1", 20, 15), picture }];
    const { canvas } = ready({ marks, client });
    await act(() => vi.advanceTimersByTimeAsync(20));
    settle();
    const across = () => ((copies.at(-1)?.x ?? 0) - at().x) / (at().w / 40);
    const home = across();
    press(canvas, 20, 15);
    move(canvas, 22, 15);
    frame();
    frame();
    expect(across()).toBeGreaterThan(home);
    expect(across()).toBeLessThan(home + 2);
    const followed = across() - home;
    settle();
    expect(across()).toBeCloseTo(home + 2, 6);
    expect(waiting.size).toBe(0);
    // Nobody goes back on their own as fast as they follow a hand.
    fireEvent.keyDown(canvas, { key: "Escape" });
    frame();
    frame();
    expect(across()).toBeLessThan(home + 2);
    expect(home + 2 - across()).toBeLessThan(followed);
    release(canvas, 22, 15);
    settle();
    press(canvas, 20, 15);
    move(canvas, 22, 15);
    settle();
    document.documentElement.dataset.motion = "reduced";
    move(canvas, 24, 15);
    frame();
    expect(across()).toBeCloseTo(home + 4, 6);
  });

  const HOME = { x: 20, y: 15 };
  /** Person 1 with a sprite, moved from HOME to `to`, on the side that is shown. */
  async function changed(
    to = { x: 23, y: 17 },
    other = mark("2", 5, 5),
    options: Options = {},
    { was = 16, is = 0, home = HOME, slow = 0, reads = Promise.resolve() } = {},
  ) {
    // 16 wide, and as tall as their number says. `slow` is only there after `reads`.
    const pictures = async ({ ids }: { ids: readonly number[] }) => {
      if (ids.includes(slow)) await reads;
      const each = ids.map((id) => [16, 0, id, 0, ...new Array<number>(16 * id * 4).fill(9)]);
      return new Uint8Array(each.flat()).buffer;
    };
    const client = { ...pictureClient(() => 1).client, pictures };
    const picture = { set: "crew", id: was, label: "Porter", field: null };
    const now = { ...mark("1", home.x, home.y), picture };
    const sides = { now, after: { ...now, ...to, picture: { ...picture, id: is || was } } };
    const stage = ready({ marks: [now, other], client, ...options });
    /** The browser takes a frame between two changes, so that nothing is ever painted in between. */
    const show = (showing: "now" | "after", more: Partial<Sides> = {}, pickedKey = "people#1") => {
      const next = { ...sides, ...more };
      const look = lookOf(40, 30, [next[showing], other]);
      stage.show({ look, sides: next, showing, pickedKey });
    };
    await act(() => vi.advanceTimersByTimeAsync(20));
    show("after");
    await act(() => vi.advanceTimersByTimeAsync(20));
    settle();
    /** Where a sprite is painted, in squares. The first is the ghost's, if there are two. */
    const squareOf = (copy: Copy | undefined) => {
      const size = at().w / 40;
      return { x: ((copy?.x ?? 0) - at().x) / size, y: ((copy?.y ?? 0) - at().y) / size };
    };
    return {
      ...stage,
      sides,
      show,
      stands: () => squareOf(copies.at(-1)),
      old: () => squareOf(copies[0]),
    };
  }
  const near = ({ x, y }: { x: number; y: number }) => ({
    x: expect.closeTo(x, 4),
    y: expect.closeTo(y, 4),
  });

  it("walks along the path between Now and After, and turns back halfway without a jump", async () => {
    const { show, stands, old, rest, store } = await changed();
    expect([old(), stands(), copies.length]).toEqual([near(HOME), near({ x: 23, y: 17 }), 2]);
    const [camera, told] = [rest(), vi.fn()];
    const stop = store.subscribe(told);
    show("now");
    const seen = [stands()];
    for (let i = 0; i < 7; i++) {
      frame();
      seen.push(stands());
    }
    // Up first, as they came down last.
    expect(seen.every(({ x, y }) => Math.abs(x - 23) < 0.01 || Math.abs(y - 15) < 0.01)).toBe(true);
    const half = stands();
    expect(half).not.toEqual(near(HOME));
    show("after");
    for (let i = 0; i < 3; i++) {
      const before = stands();
      frame();
      const { x, y } = stands();
      expect(Math.abs(x - before.x) + Math.abs(y - before.y)).toBeLessThan(0.6);
    }
    settle();
    expect(stands()).toEqual(near({ x: 23, y: 17 }));
    show("now");
    settle();
    // Back where the game has them, with nobody else there.
    expect([stands(), copies.length]).toEqual([near(HOME), 1]);
    // Neither the map nor anyone who listens has to follow.
    expect([rest(), told.mock.calls]).toEqual([camera, []]);
    stop();
  });

  it("frames the new place with its sprite, also past an edge, alike on Now and After", async () => {
    // At 2x that is 320 of the map's own pixels down, and all of the change takes 304.
    stubStageSize(960, 640);
    const { show, stage, rest } = await changed({ x: 21, y: 0 }, undefined, {}, { was: 64 });
    act(() => stage().follow(true, "change"));
    settle();
    const [camera, corner] = [rest(), at()];
    // The head is 48 above the map, with 4 more for its ring, and nothing past that is shown.
    expect(camera).toEqual({ cx: 21 * 16, cy: 160 - 52, zoom: 2 });
    show("now");
    settle();
    expect([rest(), at()]).toEqual([camera, corner]);
    show("after");
    settle();
    expect([rest(), at()]).toEqual([camera, corner]);
  });

  const LOOKS = [
    ["taller", 16, 64],
    ["shorter", 64, 16],
  ] as const;
  it.each(
    LOOKS.flatMap(([look, was, is]) =>
      [0, 15].flatMap((y) => [0, 2].map((by) => [look, y, by, was, is] as const)),
    ),
  )(
    "frames both looks of someone who gets %s on row %i, moved by %i",
    async (_look, y, by, was, is) => {
      stubStageSize(960, 640);
      const home = { x: 20, y };
      const { show, stage, rest } = await changed(
        { x: 20 + by, y },
        undefined,
        {},
        { was, is, home },
      );
      act(() => stage().follow(true, "change"));
      settle();
      const [camera, corner] = [rest(), at()];
      expect(camera?.zoom).toBeGreaterThan(2);
      const tall: number[] = [];
      for (const showing of ["now", "after"] as const) {
        show(showing);
        settle();
        expect([rest(), at()]).toEqual([camera, corner]);
        const [left = 0, top = 0, w = 0, h = 0] = dims.at(-1)?.rect ?? [];
        for (const copy of copies.filter(
          ({ x }) => Math.abs(x - at().x - 80 * (at().w / 640)) > 1,
        )) {
          tall.push(Math.round((copy.h * 640) / at().w));
          // Above the map nothing is dimmed.
          expect(Math.max(copy.y, at().y)).toBeGreaterThanOrEqual(top);
          expect(copy.y + copy.h).toBeLessThanOrEqual(top + h);
          expect(copy.x).toBeGreaterThanOrEqual(left);
          expect(copy.x + copy.w).toBeLessThanOrEqual(left + w);
          expect(copy.y).toBeGreaterThanOrEqual(0);
        }
      }
      expect(new Set(tall)).toEqual(new Set([was, is]));
    },
  );

  it.each([0, 2])(
    "keeps an old, taller look in view after a save until it has left, moved by %i",
    async (by) => {
      stubStageSize(960, 640);
      const to = { x: 20 + by, y: 0 };
      const looks = { was: 64, is: 16, home: { x: 20, y: 0 } };
      const { show, stage, rest, store, sides } = await changed(to, undefined, {}, looks);
      act(() => stage().follow(true, "change"));
      settle();
      const both = rest();
      act(() => store.dispatch({ type: "saved", edits: [], saved: SAVED }));
      show("after", { now: sides.after });
      const rests = new Set([rest()]);
      const ghosts = new Set<number>();
      for (let i = 0; waiting.size > 0 && i < 400; i++) {
        frame();
        rests.add(rest());
        if (by && copies.length === 2) ghosts.add(Math.round(((copies[0]?.h ?? 0) * 640) / at().w));
      }
      // Once, and only when nothing is left of it. Its ghost looks as they did.
      expect([[...rests][0], rests.size]).toEqual([both, 2]);
      expect([...ghosts]).toEqual(by ? [64] : []);
      expect(rest()?.cy).not.toBe(both?.cy);
    },
  );

  it("moves the map once for another look, when that has been read", async () => {
    stubStageSize(960, 640);
    let arrive = () => {};
    const reads = new Promise<void>((resolve) => {
      arrive = resolve;
    });
    const { show, stage, rest, sides } = await changed(HOME, undefined, {}, { slow: 64, reads });
    act(() => stage().follow(true, "change"));
    settle();
    const before = rest();
    const { after } = sides;
    const picture = { set: "crew", id: 64, label: "Guard", field: null };
    for (const showing of ["after", "now", "after"] as const) {
      show(showing, { after: { ...after, picture } });
      settle();
      expect(rest()).toEqual(before);
    }
    arrive();
    await act(() => vi.advanceTimersByTimeAsync(20));
    settle();
    const framed = rest();
    expect(framed?.cy).toBeLessThan(before?.cy ?? 0);
    show("now", { after: { ...after, picture } });
    settle();
    expect(rest()).toEqual(framed);
  });

  /** Lets frames pass, and gives where they were painted. A long way takes 2.6 squares at most. */
  const walked = (stands: () => { x: number; y: number }, frames: number) =>
    Array.from({ length: frames }, () => {
      const before = stands();
      frame();
      const now = stands();
      expect(Math.abs(now.x - before.x) + Math.abs(now.y - before.y)).toBeLessThan(3);
      return now;
    });
  const LEFT = {
    ...mark("1", 14, 15),
    picture: { set: "crew", id: 16, label: "Porter", field: null },
  };

  it.each([0, 3, 90])(
    "bends their way when it changes halfway, and what it comes to is known %s frames later",
    async (later) => {
      const { show, stands } = await changed({ x: 27, y: 17 });
      show("now");
      walked(stands, 6);
      expect(stands().x).toBeGreaterThan(21);
      show("after", { after: LEFT });
      walked(stands, later);
      show("after", { after: { ...LEFT, reach: { squares: 2, directions: ["up"] } } });
      walked(stands, 90);
      settle();
      expect(stands()).toEqual(near({ x: 14, y: 15 }));
      // And again on the other side.
      show("now");
      walked(stands, 4);
      show("now", { after: { ...LEFT, x: 30 } });
      walked(stands, 90);
      expect(stands()).toEqual(near(HOME));
    },
  );

  it("stays on the path when something else is drawn halfway", async () => {
    const { show, stands } = await changed();
    show("now");
    const seen = walked(stands, 3);
    for (let i = 0; i < 12; i++) {
      show("now");
      seen.push(...walked(stands, 1));
    }
    expect(seen.every(({ x, y }) => Math.abs(x - 23) < 0.01 || Math.abs(y - 15) < 0.01)).toBe(true);
    expect(seen.some(({ x }) => x > 20.5 && x < 22.5)).toBe(true);
  });

  it("goes straight to a new place, and takes the path only between Now and After", async () => {
    const { show, stands } = await changed(HOME);
    show("after", { after: { ...LEFT, y: 21 } });
    const seen = walked(stands, 8);
    expect(seen.some(({ x, y }) => x < 19 && y > 16)).toBe(true);
  });

  it("has the sprite of the other side before that is shown", async () => {
    const { show } = await changed();
    const picture = { set: "crew", id: 32, label: "Diver", field: null };
    const after = { ...mark("1", 23, 17), picture };
    show("now", { after });
    await act(() => vi.advanceTimersByTimeAsync(20));
    show("after", { after });
    frame();
    expect(copies.at(-1)?.from.height).toBe(32);
  });

  const SAVED = { key: "people#1", as: 2 };
  const ended = { discard: HOME, save: { x: 23, y: 17 } };
  /** Ends the change as the editor does: the store hears it first, and the next frame shows it. */
  const end = (how: keyof typeof ended, { store, show }: Awaited<ReturnType<typeof changed>>) => {
    act(() =>
      store.dispatch(
        how === "discard" ? { type: how } : { type: "saved", edits: [], saved: SAVED },
      ),
    );
    const at = { ...LEFT, ...ended[how] };
    show("after", { now: at, after: at });
  };

  it("walks people back along the path on Discard", async () => {
    const stage = await changed();
    const { stands, old, rest } = stage;
    const camera = rest();
    end("discard", stage);
    const seen = walked(stands, 8);
    // Up first, as they came down last, over a ghost and path that are only drawn by now.
    expect(seen.every(({ x, y }) => Math.abs(x - 23) < 0.01 || Math.abs(y - 15) < 0.01)).toBe(true);
    expect(seen.some(({ x, y }) => x > 20.5 && x < 22.9 && Math.abs(y - 15) < 0.01)).toBe(true);
    expect([copies.length, old()]).toEqual([2, near(HOME)]);
    // They can be picked where they are seen, and by the square that is theirs already.
    for (const { x, y } of [stands(), HOME]) {
      fireEvent.click(stage.canvas, on(x, y));
      expect(stage.onSquare.mock.lastCall?.[2]).toMatchObject([{ name: "Person 1" }]);
    }
    settle();
    expect([stands(), copies.length, waiting.size]).toEqual([near(HOME), 1, 0]);
    expect([rest(), fills]).toEqual([camera, []]);
  });

  it("walks them back from halfway, wherever they were going", async () => {
    for (const to of ["now", "after"] as const) {
      const stage = await changed();
      const { show, stands } = stage;
      show("now");
      walked(stands, 4);
      if (to === "after") {
        show("after");
        walked(stands, 2);
      }
      const before = stands();
      // On the way down or up, where straight back would leave the path.
      expect([before.x, before.y > 15.1]).toEqual([expect.closeTo(23, 4), true]);
      end("discard", stage);
      const seen = [before, ...walked(stands, 60)];
      const isOnWay = ({ x, y }: typeof before) =>
        Math.abs(x - 23) < 0.01 || Math.abs(y - 15) < 0.01;
      expect(seen.every(isOnWay)).toBe(true);
      settle();
      expect([stands(), copies.length]).toEqual([near(HOME), 1]);
      cleanup();
    }
  });

  it("fills with the project's colour on save, then drops the ghost and path", async () => {
    const stage = await changed();
    const { stands, canvas } = stage;
    canvas.style.color = "rgb(1, 2, 3)";
    expect(fills).toEqual([]);
    end("save", stage);
    const colours = new Set<string>();
    const seen: { reach: number; by: number; ghost: boolean }[] = [];
    for (let i = 0; waiting.size > 0 && i < 200; i++) {
      fills = [];
      frame();
      expect(stands()).toEqual(near({ x: 23, y: 17 }));
      const { reach, by } = fills[0] ?? { reach: 0, by: 0 };
      for (const { colour } of fills) colours.add(colour);
      seen.push({ reach, by, ghost: copies.length === 2 });
    }
    // It goes across first, over nearly all of them, and only then does anything fade.
    const full = seen.findIndex(({ by }, i) => i > 0 && by < (seen[i - 1]?.by ?? 0));
    expect(full).toBeGreaterThan(8);
    const filling = seen.slice(0, full);
    expect(filling.every(({ ghost }) => ghost)).toBe(true);
    expect(filling.map(({ reach }) => reach)).toEqual(
      filling.map(({ reach }) => reach).sort((a, b) => a - b),
    );
    expect(filling.at(-1)?.reach).toBeGreaterThan(0.85);
    const fading = seen.slice(full).map(({ by }) => by);
    expect(fading).toEqual([...fading].sort((a, b) => b - a));
    // A step at a time, and not all at once at the end.
    expect(fading.filter((by) => by > 0.1 && by < 0.9).length).toBeGreaterThan(5);
    expect([...colours]).toEqual(["rgb(1, 2, 3)"]);
    expect(seen.at(-1)).toEqual({ reach: 0, by: 0, ghost: false });
    expect(copies).toHaveLength(1);
  });

  it("walks to where they were saved when that is done on Now", async () => {
    const stage = await changed();
    const { show, stands, store } = stage;
    show("now");
    settle();
    const isOnWay = ({ x, y }: { x: number; y: number }) =>
      Math.abs(x - 23) < 0.01 || Math.abs(y - 15) < 0.01;
    act(() => store.dispatch({ type: "saved", edits: [], saved: SAVED }));
    // The changes are gone a moment before their new place is known, though no frame passes.
    const [old, at] = [HOME, ended.save].map((square) => ({ ...LEFT, ...square }));
    show("after", { now: old, after: old });
    show("after", { now: at, after: at });
    const seen = walked(stands, 60);
    expect(seen.every(isOnWay)).toBe(true);
    expect(seen.some(({ x }) => x > 21 && x < 22.5)).toBe(true);
    settle();
    expect([stands(), copies.length]).toEqual([near(ended.save), 1]);
  });

  it("fills for a value that moves nobody too, and once for each save of theirs", async () => {
    const { store, show } = await changed(HOME);
    const save = (key: string, as: number) =>
      act(() => store.dispatch({ type: "saved", edits: [], saved: { key, as } }));
    const filled = () => {
      show("after");
      fills = [];
      settle();
      return fills.length > 0;
    };
    save("people#2", 2);
    expect(filled()).toBe(false);
    save("people#1", 3);
    expect(filled()).toBe(true);
    expect(filled()).toBe(false);
    save("people#1", 4);
    expect(filled()).toBe(true);
  });

  it.each(["discard", "save"] as const)("forgets a %s once anything else happens", async (how) => {
    const others = {
      "a new change": ({ show }: Awaited<ReturnType<typeof changed>>) =>
        show("after", { now: { ...LEFT, ...ended[how] }, after: { ...LEFT, x: 10 } }),
      "another pick": ({ show }: Awaited<ReturnType<typeof changed>>) => {
        const at = { ...LEFT, ...ended[how] };
        show("after", { now: at, after: at }, "people#2");
      },
      "motion turned off": ({ show }: Awaited<ReturnType<typeof changed>>) => {
        const at = { ...LEFT, ...ended[how] };
        show("after", { now: at, after: at });
        document.documentElement.dataset.motion = "reduced";
      },
    };
    for (const go of Object.values(others)) {
      const stage = await changed();
      end(how, stage);
      walked(stage.stands, 2);
      go(stage);
      fills = [];
      frame();
      expect(fills).toEqual([]);
      settle();
      expect(waiting.size).toBe(0);
      cleanup();
    }
  });

  it("shows how a change ended at once with reduced motion", async () => {
    document.documentElement.dataset.motion = "reduced";
    for (const how of ["discard", "save"] as const) {
      const stage = await changed();
      end(how, stage);
      fills = [];
      frame();
      expect([stage.stands(), copies.length, waiting.size, fills]).toEqual([
        near(ended[how]),
        1,
        0,
        [],
      ]);
      cleanup();
    }
  });

  it("ends a flight when the window fills or the map is hidden, and sends nobody from under something", async () => {
    const motion = stubMotion();
    const flying = () => document.querySelectorAll(".crt-map-flying").length;
    const space: { current: MapSpace } = { current: { ...filled(ALL), full: false } };
    const stage = await changed(undefined, undefined, { space });
    const name = document.createElement("h3");
    const send = () => {
      act(() => stage.stage().fly(name));
      return flying();
    };
    expect(send()).toBe(1);
    act(() => stage.stage().measure());
    expect(flying()).toBe(1);
    for (const full of [true, false]) {
      space.current = { ...space.current, full };
      act(() => stage.stage().measure());
      expect([flying(), send()]).toEqual([0, 1]);
    }
    stubStageSize(0, 0);
    act(() => stage.stage().measure());
    expect(flying()).toBe(0);
    stubStageSize(320, 240);
    space.current = { ...space.current, covered: [ALL] };
    expect(send()).toBe(0);
    space.current = { ...space.current, covered: [] };
    expect(send()).toBe(1);
    // Wherever the name went: by a scroll, or on the way to or from a filled window.
    const places = { name: new DOMRect(10, 40, 60, 20), host: new DOMRect(0, 0, 400, 300) };
    const host = stage.canvas.closest(".crt-map-stage")?.parentElement as HTMLElement;
    vi.spyOn(name, "getBoundingClientRect").mockImplementation(() => places.name);
    vi.spyOn(host, "getBoundingClientRect").mockImplementation(() => places.host);
    const ways = {
      moved: () => Object.assign(places, { name: new DOMRect(10, 45, 60, 20) }),
      resized: () => Object.assign(places, { host: new DOMRect(0, 0, 500, 300) }),
      reduced: () => Object.assign(document.documentElement.dataset, { motion: "reduced" }),
    };
    for (const [way, go] of Object.entries(ways)) {
      send();
      for (let i = 0; i < 3; i++) frame();
      expect([way, flying()]).toEqual([way, 1]);
      go();
      frame();
      expect([way, flying()]).toEqual([way, 0]);
    }
    document.documentElement.removeAttribute("data-motion");
    // Once it lands by itself nothing goes on looking.
    send();
    settle();
    expect(waiting.size).toBe(1);
    await act(async () => motion.running(document.querySelector(".crt-map-flying"))[0]?.finish());
    frame();
    expect([flying(), waiting.size]).toEqual([0, 0]);
    // Someone who is taken along by a finger isn't sent anywhere.
    act(() => stage.store.dispatch({ type: "dragStart", key: "people#1", from: HOME }));
    expect(send()).toBe(0);
    act(() => stage.store.dispatch({ type: "dragCancel" }));
    expect(send()).toBe(1);
    stage.unmount();
    expect(flying()).toBe(0);
    motion.restore();
  });

  it("shows the ghost and path with reduced motion", async () => {
    const { show, stands, old } = await changed();
    document.documentElement.dataset.motion = "reduced";
    show("now");
    frame();
    expect([stands(), copies.length, waiting.size]).toEqual([near(HOME), 1, 0]);
    show("after");
    frame();
    expect([old(), stands(), waiting.size]).toEqual([near(HOME), near({ x: 23, y: 17 }), 0]);
  });

  it("finds them where they are painted while they walk, and by their ghost", async () => {
    const { canvas, show, stands, onSquare } = await changed({ x: 24, y: 15 });
    const found = (x: number, y: number) => {
      onSquare.mockClear();
      fireEvent.click(canvas, on(x, y));
      return (onSquare.mock.lastCall?.[2] as MapMark[]).map(({ name }) => name);
    };
    expect([found(20, 15), found(24, 15), found(22, 15)]).toEqual([["Person 1"], ["Person 1"], []]);
    show("now");
    for (let i = 0; i < 6; i++) frame();
    const { x } = stands();
    expect(x).toBeLessThan(23);
    expect(x).toBeGreaterThan(20.5);
    expect([found(x, 15), found(24, 15)]).toEqual([["Person 1"], []]);
    // Nearly home they are over their ghost, and still one person.
    for (let i = 0; i < 40 && stands().x > 20.3; i++) frame();
    expect(stands().x).toBeGreaterThan(20.01);
    expect(found(20, 15)).toEqual(["Person 1"]);
  });

  it("drags them from where they are caught, and the map from the ghost", async () => {
    const { canvas, show, stands, store, rest } = await changed({ x: 24, y: 15 });
    const before = rest();
    press(canvas, 20, 15);
    move(canvas, 21, 15);
    expect(store.getSnapshot().drag).toBeNull();
    release(canvas, 20, 15);
    letGo();
    expect(rest()).toEqual(before);
    show("now");
    for (let i = 0; i < 6; i++) frame();
    const x = Math.round(stands().x);
    press(canvas, x, 15);
    move(canvas, x + 1, 16);
    expect(dragOf(store)).toEqual({ x: x + 1, y: 16 });
    settle();
    // What they were is still there, wherever they are taken.
    expect([copies.length, stands()]).toEqual([2, near({ x: x + 1, y: 16 })]);
    move(canvas, 20, 15);
    settle();
    expect(copies).toHaveLength(1);
  });

  it("drags whoever stands where the ghost is", async () => {
    const { canvas, rest, onPick } = await changed({ x: 24, y: 15 }, mark("2", 20, 15));
    const before = rest();
    press(canvas, 20, 15);
    move(canvas, 21, 15);
    expect(onPick.mock.lastCall?.[0]).toMatchObject({ name: "Person 2" });
    release(canvas, 21, 15);
    letGo();
    expect(rest()).toEqual(before);
  });

  it("keeps showing them as they were and as they are when a look changes too", async () => {
    const { show } = await changed();
    const picture = { set: "crew", id: 32, label: "Diver", field: null };
    show("after", { after: { ...mark("1", 23, 17), picture } });
    await act(() => vi.advanceTimersByTimeAsync(20));
    settle();
    expect(copies.map(({ from }) => from.height)).toEqual([16, 32]);
  });

  it("doesn't count someone over the ghost as them, but does count a drag", async () => {
    const { canvas, store } = await changed({ x: 24, y: 15 }, mark("2", 20, 15));
    const pointed = () => store.getSnapshot().pointed;
    fireEvent.pointerMove(canvas, { pointerType: "mouse", ...on(20, 15) });
    expect(pointed()).toBe(false);
    press(canvas, 24, 15);
    // They follow on a spring, so the pointer is ahead of them.
    move(canvas, 30, 10);
    expect(pointed()).toBe(true);
  });

  it("tells when they are pointed at, by where they are painted and by their button", async () => {
    const { canvas, show, store } = await changed({ x: 24, y: 15 });
    const pointed = () => store.getSnapshot().pointed;
    const at = (x: number, y: number) => {
      fireEvent.pointerMove(canvas, { pointerType: "mouse", ...on(x, y) });
      return pointed();
    };
    expect(pointed()).toBe(false);
    // Themselves, their ghost, nobody and someone else.
    expect([at(24, 15), at(20, 15), at(22, 15), at(5, 5)]).toEqual([true, true, false, false]);
    // They walk off under a pointer that stays.
    expect(at(24, 15)).toBe(true);
    show("now");
    settle();
    expect(pointed()).toBe(false);
    show("after");
    settle();
    expect(pointed()).toBe(true);
    fireEvent.pointerLeave(canvas);
    expect(pointed()).toBe(false);
    const button = screen.getByRole("button", { name: /^Person 1/ });
    act(() => button.focus());
    expect(pointed()).toBe(true);
    act(() => screen.getByRole("button", { name: /^Person 2/ }).focus());
    expect(pointed()).toBe(false);
    act(() => button.focus());
    cleanup();
    expect(pointed()).toBe(false);
  });

  it("moves the picked person with the arrow keys, from the map and from their own button", () => {
    const { canvas, store } = ready();
    expect(fireEvent.keyDown(canvas, { key: "ArrowRight" })).toBe(false);
    expect(draftOf(store)).toEqual({ x: u8(21) });
    const [other, own] = theButtons() as [HTMLElement, HTMLElement];
    expect(fireEvent.keyDown(own, { key: "ArrowUp" })).toBe(false);
    expect(draftOf(store)).toEqual({ x: u8(21), y: u8(14) });
    // Someone else's button is not theirs, and keys with others are something else's.
    expect(fireEvent.keyDown(other, { key: "ArrowUp" })).toBe(true);
    for (const more of [{ ctrlKey: true }, { altKey: true }, { metaKey: true }])
      expect(fireEvent.keyDown(canvas, { key: "ArrowUp", ...more })).toBe(true);
    expect(draftOf(store)).toEqual({ x: u8(21), y: u8(14) });
    const before = store.getSnapshot().camera;
    fireEvent.keyDown(canvas, { key: "ArrowUp", shiftKey: true });
    expect(draftOf(store)).toEqual({ x: u8(21), y: u8(14) });
    expect(store.getSnapshot().camera).not.toBe(before);
  });

  it("brings someone back into view when a key moves them out of it, and only then", () => {
    const { canvas, show, rest, store } = ready();
    const nudge = (key: string, x: number, y: number) => {
      fireEvent.keyDown(canvas, { key });
      show({ look: lookOf(40, 30, [mark("1", x, y), mark("2", 5, 5)]), pickedKey: "people#1" });
    };
    const middle = rest();
    nudge("ArrowRight", 21, 15);
    expect(rest()).toBe(middle);
    for (let i = 0; i < 4; i++) fireEvent.keyDown(canvas, { key: "ArrowLeft", shiftKey: true });
    const away = rest();
    expect(away?.cx).toBeLessThan(200);
    nudge("ArrowRight", 22, 15);
    // 80 of the map's pixels fit on each side of the middle, 4 of them for the rings.
    expect(rest()?.cx).toBe(23 * 16 + 4 - 80);
    act(() =>
      store.dispatch({ type: "rest", mapId: "deck", camera: rest() as Camera, least: 0.5 }),
    );
    // A new version that moves them brings nobody back.
    for (let i = 0; i < 4; i++) fireEvent.keyDown(canvas, { key: "ArrowLeft", shiftKey: true });
    const mine = rest();
    show({ look: lookOf(40, 30, [mark("1", 30, 15)]), pickedKey: "people#1" });
    expect(rest()).toBe(mine);
  });
});

describe("Where the agent looks", () => {
  const far = mark("9", 36, 15);
  const near = mark("8", 20, 15);
  const point = (store: MapStore, key: string | null, square: Square | null = null, seq = 1) =>
    act(() => {
      store.dispatch({ type: "agentLook", look: { mapId: "deck", key, square, seq } });
    });
  const go = (store: MapStore, isAsked = false) =>
    act(() => store.dispatch({ type: "goToAgent", isAsked }));
  /** At 2x, 20 by 15 squares are in view, around the middle. */
  const close = (more: Options = {}) => {
    const map = open({ marks: [near, far], ...more });
    map.zoom(1.5);
    settle();
    return map;
  };

  it("points to them from the edge while they are out of view, and asks for no more frames", () => {
    const { store, wheel, stage } = close();
    point(store, "people#8");
    settle();
    expect([arrow, store.getSnapshot().agentAway]).toEqual([null, false]);
    point(store, "people#9", null, 2);
    settle();
    expect(arrow).toMatchObject({ x: 320 - 17, angle: expect.any(Number) });
    expect(Math.abs(arrow?.angle ?? 90)).toBeLessThan(5);
    expect([store.getSnapshot().agentAway, waiting.size]).toEqual([true, 0]);
    // Nothing moved, and it is gone once you bring them into view yourself.
    expect(store.getSnapshot().camera?.cx).toBe(320);
    wheel({ deltaX: 400 });
    letGo();
    expect([arrow, store.getSnapshot().agentAway]).toEqual([null, false]);
    stage().zoom(-1);
    settle();
    point(store, null, { x: 0, y: 29 }, 3);
    settle();
    expect(arrow?.angle).toBeGreaterThan(90);
    point(store, null, { x: 40, y: 2 }, 4);
    settle();
    // There is no such square on this map.
    expect([arrow, store.getSnapshot().agentAway]).toEqual([null, false]);
  });

  it("keeps the arrow in the part that nothing covers, at every size", () => {
    const free = { x: 0, y: 0, w: 200, h: 240 };
    const over = { x: 200, y: 0, w: 120, h: 240 };
    const space = { current: filled(free, [over]) };
    const { store } = close({ space });
    // On the stage, but under what floats over it.
    const [under, seen] = [25, 18].map((x) => ({ x, y: 15 }));
    point(store, null, seen);
    settle();
    expect(arrow).toBeNull();
    point(store, null, under, 2);
    settle();
    expect(arrow).toMatchObject({ x: 200 - 17 });
    for (const [w, h] of [
      [120, 240],
      [200, 90],
      [60, 60],
    ] as const) {
      space.current = filled({ x: 0, y: 0, w, h }, [
        { x: w, y: 0, w: 320 - w, h: 240 },
        { x: 0, y: h, w: 320, h: 240 - h },
      ]);
      for (const tell of resize) act(() => tell());
      settle();
      const { x = -1, y = -1 } = arrow ?? {};
      expect([x > 0 && x <= w - 13, y > 0 && y <= h - 13]).toEqual([true, true]);
    }
  });

  it("keeps the arrow off what is said about the agent", () => {
    const { store, show } = close();
    const own = Object.getOwnPropertyDescriptor(Element.prototype, "clientHeight")?.get;
    vi.spyOn(Element.prototype, "clientHeight", "get").mockImplementation(function (this: Element) {
      return this.parentElement?.className === "crt-map-agent" ? 60 : own?.call(this);
    });
    show({ note: "The agent points there" });
    for (const tell of resize) act(() => tell());
    point(store, null, { x: 20, y: 29 });
    settle();
    expect(arrow?.angle).toBeGreaterThan(80);
    expect(arrow?.y).toBeLessThanOrEqual(240 - 60 - 13);
  });

  it("goes to them once with the one camera, at the zoom that is there", () => {
    const { store } = close();
    point(store, "people#9");
    go(store);
    expect(settle()).toBeGreaterThan(5);
    const { camera, agentDue, agentAway, follow } = store.getSnapshot();
    expect([camera?.zoom, agentDue, agentAway, follow]).toEqual([2, false, false, "free"]);
    expect(camera?.cx).toBeGreaterThan(420);
    expect(arrow).toBeNull();
  });

  it("jumps there with reduced motion", () => {
    document.documentElement.dataset.motion = "reduced";
    const { store } = close();
    point(store, "people#9");
    go(store);
    expect(settle()).toBeLessThan(3);
    expect(store.getSnapshot().agentAway).toBe(false);
  });

  it("leaves the whole map whole, also where it is smaller than any step", () => {
    for (const size of [[40, 30] as const, [120, 90] as const]) {
      const { store, rest } = open({ size, marks: [far] });
      settle();
      const was = rest();
      point(store, "people#9");
      go(store, true);
      settle();
      expect([rest(), store.getSnapshot().follow, arrow]).toEqual([was, "whole", null]);
      cleanup();
    }
  });

  it("leaves what you follow in view, and only points, until you ask", () => {
    const store = createMapStore();
    store.dispatch({ type: "pick", pick: { mapId: "deck", key: "people#8" } });
    const { stage, rest } = close({ store, pickedKey: "people#8" });
    act(() => stage().follow(true, "change"));
    settle();
    const was = rest();
    point(store, "people#9");
    go(store);
    settle();
    expect([rest(), store.getSnapshot().follow]).toEqual([was, "change"]);
    expect(arrow).not.toBeNull();
    go(store, true);
    settle();
    expect([store.getSnapshot().follow, arrow]).toEqual(["free", null]);
    expect(store.getSnapshot().pick?.key).toBe("people#8");
  });

  it("waits for a map that isn't read yet, unless you move it first", () => {
    for (const isMoved of [false, true]) {
      const { store, show, stage, zoom } = open({ marks: [far], look: null });
      zoom(1.5);
      act(() => store.dispatch({ type: "resumeAgent" }));
      settle();
      point(store, "people#9");
      go(store);
      settle();
      expect(store.getSnapshot().agentDue).toBe(true);
      if (isMoved) act(() => stage().zoom(1));
      show({ look: lookOf(40, 30, [far]) });
      settle();
      const { agentDue, agentAway } = store.getSnapshot();
      expect([agentDue, agentAway]).toEqual([false, isMoved]);
      cleanup();
    }
  });

  it.each(["a pan", "a pinch", "the wheel", "a zoom button", "the keyboard"])(
    "is paused by %s",
    (what) => {
      const { store, canvas, wheel, stage } = close();
      act(() => store.dispatch({ type: "resumeAgent" }));
      const at = { pointerId: 1, clientY: 50 };
      if (what === "a pan") {
        fireEvent.pointerDown(canvas, { ...at, clientX: 100 });
        fireEvent.pointerMove(canvas, { ...at, buttons: 1, clientX: 60 });
        fireEvent.pointerUp(canvas, { ...at, clientX: 60 });
      } else if (what === "a pinch") wheel({ ctrlKey: true, deltaY: -30, clientX: 9, clientY: 9 });
      else if (what === "the wheel") wheel({ deltaX: 30 });
      else if (what === "a zoom button") act(() => stage().zoom(1));
      else fireEvent.keyDown(canvas, { key: "ArrowLeft", shiftKey: true });
      expect(store.getSnapshot().agentPaused).toBe(true);
    },
  );

  it("isn't paused by what moves the map for you", () => {
    const { store, stage } = close({ pickedKey: "people#8" });
    act(() => store.dispatch({ type: "resumeAgent" }));
    act(() => stage().reveal(far));
    act(() => stage().follow(true));
    for (const tell of resize) act(() => tell());
    expect(store.getSnapshot().agentPaused).toBe(false);
  });
});

describe("What the agent read", () => {
  const read = (key: string, square: Square | null = null) => ({ key, square });
  // The whole map is at 0.5x, so a square is 8 across, and the first one is in the corner.
  const [first, second] = [
    { x: 4, y: 4 },
    { x: 12, y: 12 },
  ];

  it("gets a ring that comes and goes softly, and asks for no frames at rest", () => {
    const { show } = open();
    settle();
    expect([ringed, waiting.size]).toEqual([null, 0]);
    const one = read("people#1");
    show({ read: one });
    frame();
    frame();
    expect(ringed?.by ?? 0).toBeLessThan(0.6);
    settle();
    expect([ringed, waiting.size]).toEqual([expect.objectContaining({ ...first, by: 1 }), 0]);
    // Wider and higher than the square, so that it goes around a box there.
    expect([(ringed?.w ?? 0) > 4, (ringed?.h ?? 0) > 4]).toEqual([true, true]);
    show({ read: null });
    frame();
    frame();
    expect(ringed).toMatchObject(first);
    expect(ringed?.by).toBeLessThan(1);
    settle();
    expect([ringed, waiting.size]).toEqual([null, 0]);
  });

  it("starts again around someone else, and around a square", () => {
    const { show } = open();
    show({ read: read("people#1") });
    settle();
    show({ read: read("people#2") });
    frame();
    frame();
    expect(ringed).toMatchObject(second);
    expect(ringed?.by).toBeLessThan(0.6);
    settle();
    show({ read: read("maps#deck", { x: 0, y: 0 }) });
    settle();
    expect(ringed).toMatchObject({ ...first, by: 1 });
    show({ read: read("people#7") });
    settle();
    expect(ringed).toBeNull();
  });

  it("is there and gone at once with reduced motion", () => {
    document.documentElement.dataset.motion = "reduced";
    const { show } = open();
    settle();
    show({ read: read("people#1") });
    expect(settle()).toBeLessThan(3);
    expect(ringed).toMatchObject({ ...first, by: 1 });
    show({ read: null });
    expect(settle()).toBeLessThan(3);
    expect(ringed).toBeNull();
  });

  it("goes round all of a person, not only their square", async () => {
    const { client } = pictureClient(() => 32);
    const picture = { set: "walkers", id: 1, label: "Porter", field: "look" };
    const { show } = open({ client, marks: [{ ...mark("1", 5), picture }, mark("2", 9)] });
    settle();
    await act(async () => {
      for (let i = 0; i < 12; i++) await Promise.resolve();
    });
    show({ read: read("people#1") });
    settle();
    const person = ringed;
    show({ read: read("maps#deck", { x: 5, y: 5 }) });
    settle();
    expect(person?.w).toBeGreaterThan(ringed?.w ?? 0);
  });
});

describe("What the agent suggests", () => {
  const moving = (proposalId: string, who: MapMark, x: number, y: number): MapSuggestion => ({
    proposalId,
    key: markKey(who),
    person: `${who.record?.schema_id}:${who.record?.id}`,
    from: { x: who.x, y: who.y },
    to: { x, y },
    mark: { ...who, x, y },
    isTheirs: true,
    room: null,
  });
  const [one, two] = [mark("1", 0), mark("2", 1)];
  const [first, second] = [moving("a", one, 10, 10), moving("b", two, 20, 10)];
  // The whole map is at 0.5x, so a square is 8 across, and the first one is in the corner.
  const middle = (x: number, y: number) => ({ x: x * 8 + 4, y: y * 8 + 4 });
  const over = (x: number, y: number) => {
    const at = middle(x, y);
    return { pointerType: "mouse", clientX: at.x, clientY: at.y };
  };
  const strengths = () => dashed.map(({ by }) => Number(by.toFixed(2)));

  it("arrives and leaves softly, and asks for no frames at rest", () => {
    const { show } = open();
    settle();
    expect([dashed, waiting.size]).toEqual([[], 0]);
    show({ suggested: [first] });
    frame();
    frame();
    expect(strengths()[0]).toBeLessThan(0.3);
    settle();
    expect([dashed, waiting.size]).toEqual([[{ ...middle(10, 10), by: 0.45 }], 0]);
    show({ suggested: [] });
    frame();
    frame();
    expect(strengths()[0]).toBeGreaterThan(0.1);
    settle();
    expect([dashed, waiting.size]).toEqual([[], 0]);
  });

  it("is there and gone at once with reduced motion", () => {
    document.documentElement.dataset.motion = "reduced";
    const { show } = open();
    settle();
    show({ suggested: [first] });
    expect(settle()).toBeLessThan(3);
    expect(strengths()).toEqual([0.45]);
    show({ suggested: [] });
    expect(settle()).toBeLessThan(3);
    expect(dashed).toEqual([]);
  });

  it("goes on from where it is when its values change, without coming again", () => {
    const { show } = open();
    show({ suggested: [first] });
    settle();
    show({ suggested: [moving("a", one, 12, 10), second] });
    frame();
    frame();
    expect(dashed[0]).toEqual({ ...middle(12, 10), by: 0.45 });
    expect(strengths()[1]).toBeLessThan(0.3);
  });

  it("is drawn once the stage has a size", () => {
    stubStageSize(0, 0);
    const { show } = open();
    show({ suggested: [first] });
    settle();
    expect(dashed).toEqual([]);
    stubStageSize(320, 240);
    for (const tell of resize) act(() => tell());
    settle();
    expect(strengths()).toEqual([0.45]);
  });

  it("is bright for the pointer on it or on whoever it is about, and for the keyboard", () => {
    const { canvas, show } = open();
    show({ suggested: [first, second] });
    settle();
    const at = (x: number, y: number) => {
      fireEvent.pointerMove(canvas, over(x, y));
      settle();
      return strengths().join();
    };
    // The bright one is painted last.
    expect([at(10, 10), dashed[1]?.x]).toEqual(["0.45,1", middle(10, 10).x]);
    expect([at(20, 10), dashed[1]?.x]).toEqual(["0.45,1", middle(20, 10).x]);
    expect([at(0, 0), dashed[1]?.x]).toEqual(["0.45,1", middle(10, 10).x]);
    expect(at(5, 20)).toBe("0.45,0.45");
    act(() => screen.getByRole("button", { name: /^Person 2/ }).focus());
    settle();
    expect(dashed[1]).toMatchObject({ x: middle(20, 10).x, by: 1 });
    expect(waiting.size).toBe(0);
  });

  it("lights everyone in one suggestion together", () => {
    const { canvas, show } = open();
    show({ suggested: [first, moving("a", two, 20, 10), moving("c", two, 30, 10)] });
    settle();
    fireEvent.pointerMove(canvas, over(10, 10));
    settle();
    expect(strengths()).toEqual([0.45, 1, 1]);
  });

  it("is bright while it is reviewed, and Follow change shows all it changes", () => {
    const { rest, show, stage, store } = open({ size: [100, 80] });
    const far = moving("b", two, 60, 40);
    show({ suggested: [first, far, moving("b", one, 50, 50)] });
    settle();
    act(() => stage().follow(true, "change"));
    expect(store.getSnapshot().follow).toBe("whole");
    act(() => store.dispatch({ type: "openReview", proposalId: "b" }));
    settle();
    expect(strengths()).toEqual([0.45, 1, 1]);
    act(() => stage().follow(true, "change"));
    settle();
    const inView = (x: number, y: number) => {
      const { cx, cy, zoom } = rest() ?? { cx: 0, cy: 0, zoom: 0 };
      const [dx, dy] = [Math.abs(x * 16 + 8 - cx), Math.abs(y * 16 + 8 - cy)];
      return dx * zoom < 160 && dy * zoom < 120;
    };
    expect([inView(0, 0), inView(60, 40), inView(50, 50)]).toEqual([true, true, true]);
    // As it is moved, so is what the map shows.
    show({ suggested: [first, moving("b", two, 90, 70)] });
    settle();
    expect([inView(1, 1), inView(90, 70)]).toEqual([true, true]);
    act(() => store.dispatch({ type: "closeReview" }));
    settle();
    expect(strengths()).toEqual([0.45, 0.45]);
    expect(store.getSnapshot().follow).not.toBe("change");
    expect(waiting.size).toBe(0);
  });

  it("draws at most two around each other on one square, and says how many there are", () => {
    const { canvas, show } = open();
    const all = ["a", "b", "c", "d"].map((id) => moving(id, one, 10, 10));
    show({ suggested: [...all, moving("e", one, 12, 10), second] });
    settle();
    expect(strengths()).toEqual([0.45, 0.45, 0.45, 0.45]);
    const [inner = 0, outer = 0, ...others] = boxed;
    expect(outer).toBeGreaterThan(inner + 4);
    expect(others).toEqual([inner, inner]);
    // The one pointed at is drawn wherever it is in the row.
    fireEvent.pointerMove(canvas, over(10, 10));
    settle();
    expect(Math.max(...boxed)).toBe(outer);
    expect(strengths().filter((by) => by === 1).length).toBeGreaterThan(1);
    const words = screen
      .getByRole("button", { name: /^Person 1/ })
      .getAttribute("aria-description");
    expect(words).toBe(
      "The agent suggests moving them to 10 across, 10 down (4 suggestions). The agent suggests moving them to 12 across, 10 down",
    );
  });

  it("leaves the map and a pan under it as they are, and a click there opens its review", () => {
    const { canvas, onSquare, rest, show, store, zoom } = open();
    zoom(1.5);
    settle();
    const at = { pointerId: 1, clientY: 50 };
    fireEvent.pointerDown(canvas, { ...at, clientX: 100 });
    fireEvent.pointerMove(canvas, { ...at, buttons: 1, clientX: 60 });
    settle();
    const [before, left] = [rest(), drawn.at(-1)?.x ?? 0];
    show({ suggested: [first, moving("b", two, 39, 29)] });
    settle();
    expect([rest(), drawn.at(-1)?.x]).toEqual([before, left]);
    fireEvent.pointerMove(canvas, { ...at, buttons: 1, clientX: 40 });
    settle();
    expect(drawn.at(-1)?.x).toBe(left - 20);
    fireEvent.pointerUp(canvas, { ...at, clientX: 40 });
    settle();
    const size = (drawn.at(-1)?.w ?? 0) / 40;
    const { x = 0, y = 0 } = drawn.at(-1) ?? {};
    const spot = { clientX: x + 10.5 * size, clientY: y + 10.5 * size };
    fireEvent.pointerDown(canvas, { pointerId: 1, ...spot });
    fireEvent.pointerUp(canvas, { pointerId: 1, ...spot });
    fireEvent.click(canvas, spot);
    expect(onSquare).not.toHaveBeenCalled();
    expect(store.getSnapshot().review?.proposalId).toBe("a");
  });

  it("goes along with a drag while the map holds still, and rests after it", () => {
    const { canvas, rest, show, stage, store } = open({ size: [100, 80] });
    const room = {
      ref: { schema_id: "people", id: "1" },
      x: { field: "x", base: { kind: "u8", value: 0 }, min: 0, max: 30 },
      y: { field: "y", base: { kind: "u8", value: 0 }, min: 0, max: 79 },
    } as const;
    show({ suggested: [{ ...first, room }] });
    act(() => store.dispatch({ type: "openReview", proposalId: "a" }));
    act(() => stage().follow(true, "change"));
    settle();
    const before = rest();
    const { x, y } = dashed[0] ?? { x: 0, y: 0 };
    const at = (dx: number, buttons = 1) => ({
      pointerId: 1,
      buttons,
      clientX: x + dx,
      clientY: y,
    });
    fireEvent.pointerDown(canvas, at(0));
    fireEvent.pointerMove(canvas, at(40));
    settle();
    expect(dashed[0]?.x).toBeGreaterThan(x + 20);
    expect([rest(), waiting.size]).toEqual([before, 0]);
    // Nowhere they may not stand, however far the pointer goes.
    fireEvent.pointerMove(canvas, at(5000));
    settle();
    expect([rest(), waiting.size]).toEqual([before, 0]);
    // Nobody takes the drop here, so it goes back.
    fireEvent.pointerUp(canvas, at(5000, 0));
    settle();
    expect(dashed[0]?.x).toBeCloseTo(x);
    expect([rest(), waiting.size]).toEqual([before, 0]);
  });

  describe("two fingers", () => {
    const finger = (pointerId: number, x: number, buttons = 1) => ({
      ...{ pointerId, buttons, pointerType: "touch", clientX: x, clientY: 100 },
    });
    const room = {
      ref: { schema_id: "people", id: "1" },
      x: { field: "x", base: { kind: "u8", value: 0 }, min: 0, max: 39 },
      y: { field: "y", base: { kind: "u8", value: 0 }, min: 0, max: 29 },
    } as const;
    const ready = () => {
      const stage = open();
      // Middle: 100,100.
      const on = { ...moving("a", one, 12, 12), room };
      stage.show({ suggested: [on] });
      settle();
      return stage;
    };
    const spread = (canvas: HTMLElement) => {
      fireEvent.pointerDown(canvas, finger(2, 140));
      fireEvent.pointerMove(canvas, finger(2, 180));
      fireEvent.pointerMove(canvas, finger(1, 60));
      settle();
      for (const id of [1, 2]) fireEvent.pointerUp(canvas, finger(id, 100, 0));
      fireEvent.click(canvas, finger(1, 60, 0));
      letGo();
    };

    it("zoom, and open or move nothing that is under them", () => {
      const { canvas, rest, store } = ready();
      const before = rest()?.zoom ?? 0;
      fireEvent.pointerDown(canvas, finger(1, 100));
      spread(canvas);
      expect(rest()?.zoom).toBeGreaterThan(before * 2);
      expect(store.getSnapshot().review).toBeNull();
      expect(waiting.size).toBe(0);
    });

    it("leave the one that stays to pan the map, which opens and moves nothing", () => {
      const { canvas, onSquare, rest, store } = ready();
      for (const id of [1, 2]) fireEvent.pointerDown(canvas, finger(id, 40 + 60 * id));
      fireEvent.pointerMove(canvas, finger(2, 280));
      settle();
      fireEvent.pointerUp(canvas, finger(2, 280, 0));
      const zoom = rest()?.zoom ?? 0;
      settle();
      const before = drawn.at(-1)?.x ?? 0;
      // A finger is never quite still.
      fireEvent.pointerMove(canvas, finger(1, 98));
      settle();
      expect(drawn.at(-1)?.x).toBe(before);
      fireEvent.pointerMove(canvas, finger(1, 80));
      settle();
      expect(drawn.at(-1)?.x).toBeCloseTo(before - 20);
      fireEvent.pointerUp(canvas, finger(1, 80, 0));
      fireEvent.click(canvas, finger(1, 80, 0));
      letGo();
      expect([rest()?.zoom, waiting.size]).toEqual([zoom, 0]);
      expect(store.getSnapshot()).toMatchObject({ review: null, draft: [], drag: null });
      expect(onSquare).not.toHaveBeenCalled();
    });

    it("are left to WebKit where it tells of a pinch by itself", () => {
      vi.stubGlobal("GestureEvent", class {});
      const { canvas, rest, store } = ready();
      const before = rest()?.zoom ?? 0;
      fireEvent.pointerDown(canvas, finger(1, 100));
      spread(canvas);
      expect(rest()?.zoom).toBe(before);
      expect(store.getSnapshot().review).toBeNull();
      vi.unstubAllGlobals();
    });

    it("put an outline back that one of them was moving", () => {
      const { canvas, rest, store } = ready();
      const [before, at] = [rest()?.zoom ?? 0, dashed[0]?.x ?? 0];
      fireEvent.pointerDown(canvas, finger(1, 100));
      fireEvent.pointerMove(canvas, finger(1, 130));
      settle();
      expect(dashed[0]?.x).toBeGreaterThan(at);
      fireEvent.pointerDown(canvas, finger(2, 170));
      settle();
      expect(dashed[0]?.x).toBe(at);
      fireEvent.pointerMove(canvas, finger(2, 250));
      settle();
      for (const id of [2, 1]) fireEvent.pointerUp(canvas, finger(id, 200, 0));
      letGo();
      expect(rest()?.zoom).toBeGreaterThan(before);
      expect(store.getSnapshot()).toMatchObject({ review: { proposalId: "a" }, draft: [] });
    });
  });
});
