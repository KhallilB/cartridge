// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import type { MapMark } from "./look";
import { paintMap, watchColour, watchDensity } from "./paint";

afterEach(() => vi.restoreAllMocks());

const person: MapMark = { kind: "person", name: "A", x: 0, y: 0, leads_to: null, note: null };

/** What is drawn at a zoom: whether the art was smoothed, and the width of a person's box. */
function draw(zoom: number) {
  const seen = { smooth: true, box: 0 };
  const context = {
    imageSmoothingEnabled: true,
    setTransform: () => {},
    clearRect: () => {},
    drawImage: () => {
      seen.smooth = context.imageSmoothingEnabled;
    },
    strokeRect: (_x: number, _y: number, w: number) => {
      seen.box = w;
    },
  };
  const canvas = document.createElement("canvas");
  vi.spyOn(canvas, "getContext").mockReturnValue(context as unknown as null);
  const scene = { art: document.createElement("canvas"), marks: [person], picked: undefined };
  paintMap(canvas, scene, { cx: 0, cy: 0, zoom }, { x: 0, y: 0, w: 100, h: 100 }, 1);
  return seen;
}

it("smooths the art only below half a step", () => {
  expect([0.1, 0.49, 0.5, 0.75, 1, 6].map((zoom) => draw(zoom).smooth)).toEqual([
    true,
    true,
    false,
    false,
    false,
    false,
  ]);
});

it("still draws a box for people on a very small map", () => {
  expect(draw(0.05).box).toBeGreaterThan(0);
  expect(draw(0.5).box).toBe(6);
});

it("makes the canvas as large as its space on any screen", () => {
  const canvas = document.createElement("canvas");
  vi.spyOn(canvas, "getContext").mockReturnValue(null);
  const scene = { art: document.createElement("canvas"), marks: [], picked: undefined };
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
