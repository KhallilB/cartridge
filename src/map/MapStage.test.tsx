// @vitest-environment jsdom
import { act, cleanup, createEvent, fireEvent, render, screen } from "@testing-library/react";
import { type RefObject, createRef } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { stubStageSize } from "../testing/fakeStage";
import { MapStage, type MapStageHandle } from "./MapStage";
import type { MapMark } from "./look";
import { type MapStore, createMapStore } from "./mapStore";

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
const art = (across: number, down: number) => ({
  widthPx: across * 16,
  heightPx: down * 16,
  pixels: new Uint8ClampedArray(across * down * 16 * 16 * 4),
});

/** Every copy of the art onto the stage: where, and how large. */
let drawn: { x: number; y: number; w: number; h: number }[] = [];
let painted = 0;
const rings: number[] = [];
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
  rings.length = 0;
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  stubStageSize(320, 240);
  let id = 0;
  vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => {
    waiting.set(++id, run);
    return id;
  });
  vi.stubGlobal("cancelAnimationFrame", (asked: number) => waiting.delete(asked));
  vi.stubGlobal("ImageData", class {});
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
  const context = {
    lineWidth: 0,
    setTransform: () => {},
    clearRect: () => {},
    fillRect: () => {},
    putImageData: () => painted++,
    strokeRect: () => rings.push(context.lineWidth),
    drawImage: (_art: unknown, x: number, y: number, w: number, h: number) =>
      drawn.push({ x, y, w, h }),
  };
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
}
/** A 40 by 30 map at first: 640 by 480 of its own pixels, which just fits at 0.5x. */
function open({ store, size = [40, 30], marks = MARKS, pickedKey = null }: Options = {}) {
  const held = store ?? createMapStore();
  if (!store) held.dispatch({ type: "openMap", mapId: "deck" });
  const [onPick, onSquare] = [vi.fn(), vi.fn()];
  const ref: RefObject<MapStageHandle | null> = createRef();
  const image = art(...size);
  const view = (props: { pickedKey?: string | null; image?: typeof image } = {}) => (
    <MapStage
      ref={ref}
      mapId="deck"
      name="Deck"
      image={image}
      marks={marks}
      pickedKey={pickedKey}
      store={held}
      onPick={onPick}
      onSquare={onSquare}
      {...props}
    />
  );
  const { rerender, unmount } = render(view());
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
    // A long pan sideways outweighs a few steps that stray.
    for (let i = 0; i < 6; i++) taken({ deltaX: 30, deltaY: 2 });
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
    expect(onSquare).toHaveBeenLastCalledWith(70, 99);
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

describe("Picking on the stage", () => {
  it("clicks the square seen on screen, also while the camera moves", () => {
    const { canvas, onSquare, zoom } = open({ size: [8, 6] });
    const click = (clientX: number, clientY: number) => {
      fireEvent.click(canvas, { clientX, clientY });
      return onSquare.mock.lastCall;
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

  it("brings who an arrow key picks into view", () => {
    const far = [mark("1", 0), mark("2", 39, 29)];
    const { canvas, onPick, rest, store, zoom } = open({ marks: far, pickedKey: "people#1" });
    zoom(1.5);
    act(() => store.dispatch({ type: "follow", follow: "whole" }));
    settle();
    fireEvent.keyDown(canvas, { key: "ArrowDown" });
    expect(onPick).toHaveBeenLastCalledWith(far[1]);
    expect(rest()).toEqual({ cx: 560, cy: 420, zoom: 2 });
    expect(store.getSnapshot().follow).toBe("whole");
  });

  it("cycles marks with arrow keys and clears the pick with Escape", () => {
    const { canvas, onPick, show } = open();
    fireEvent.keyDown(canvas, { key: "ArrowDown" });
    expect(onPick).toHaveBeenLastCalledWith(MARKS[0]);
    show({ pickedKey: "people#1" });
    fireEvent.keyDown(canvas, { key: "ArrowRight" });
    expect(onPick).toHaveBeenLastCalledWith(MARKS[1]);
    show({ pickedKey: "people#2" });
    fireEvent.keyDown(canvas, { key: "ArrowUp" });
    expect(onPick).toHaveBeenLastCalledWith(MARKS[0]);
    // Used here, so it must not also stop the agent.
    expect(fireEvent.keyDown(canvas, { key: "Escape" })).toBe(false);
    expect(onPick).toHaveBeenLastCalledWith(null);
  });

  it("draws whoever is picked last, so nobody else on the square covers the ring", () => {
    open({ marks: [mark("1", 0), mark("2", 0), mark("3", 0)], pickedKey: "people#1" });
    expect(rings).toEqual([1, 1, 2]);
  });
});
