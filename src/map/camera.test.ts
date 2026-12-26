import { describe, expect, it } from "vitest";
import {
  type Camera,
  type Motion,
  type Rect,
  changeRect,
  edgePoint,
  fit,
  fitWhole,
  hasRoom,
  keepOnMap,
  mapCorner,
  nearestOnMap,
  pan,
  readWheel,
  restAt,
  restZoom,
  reveal,
  seen,
  settleZoom,
  shift,
  snap,
  squareRect,
  stepCamera,
  stepZoom,
  toSquare,
  zoomAt,
} from "./camera";
import { METATILE_PX } from "./mapModel";

const rect = (x: number, y: number, w: number, h: number): Rect => ({ x, y, w, h });
const MAP = rect(0, 0, 640, 480);
/** A panel covers the left 100 and the top 40. */
const CLEAR = rect(100, 40, 300, 200);
const onScreen = (camera: Camera, clear: Rect, x: number, y: number) => {
  const corner = mapCorner(camera, clear);
  return { x: corner.x + x * camera.zoom, y: corner.y + y * camera.zoom };
};

/** Steps until everything has settled, and says what was seen at each frame. */
function run(from: Motion, to: Camera, reduced = false) {
  const frames: Camera[] = [];
  let motion = from;
  do {
    motion = stepCamera(motion, to, 1 / 60, reduced);
    frames.push(seen(motion));
  } while (motion.some((one) => !one.settled) && frames.length < 600);
  return { motion, frames };
}

describe("Where the camera rests", () => {
  it("reaches around both places of a change, and all that is seen from them", () => {
    const [from, to] = [
      { x: 2, y: 3 },
      { x: 5, y: 1 },
    ];
    expect(changeRect(from, from, [])).toEqual(rect(32, 48, 16, 16));
    expect(changeRect(from, to, [])).toEqual(rect(32, 16, 64, 48));
    expect(changeRect(to, from, [{ x: 9, y: 1 }])).toEqual(rect(32, 16, 128, 48));
  });

  it("rests only at half steps", () => {
    expect([1.74, 0.2, 9, 2, 2.5].map(restZoom)).toEqual([1.5, 0.5, 6, 2, 2.5]);
  });

  it("fits a target inside the space panels leave", () => {
    const target = rect(160, 80, 64, 32);
    const camera = fit(target, CLEAR, 16);
    expect(camera).toEqual({ cx: 192, cy: 96, zoom: 4 });
    expect(onScreen(camera, CLEAR, 160, 80)).toEqual({ x: 122, y: 76 });
    expect(onScreen(camera, CLEAR, 224, 112)).toEqual({ x: 378, y: 204 });
    // Too large for the smallest zoom, so its middle is shown.
    expect(fit(rect(0, 0, 2048, 2048), CLEAR, 16)).toEqual({ cx: 1024, cy: 1024, zoom: 0.5 });
  });

  it("shows a whole map that is too large for half a step at the exact zoom that fits", () => {
    const large = rect(0, 0, 2048, 1024);
    const camera = fitWhole(large, CLEAR, 16);
    expect(camera).toEqual({ cx: 1024, cy: 512, zoom: 300 / 2048 });
    expect(onScreen(camera, CLEAR, 0, 0).x).toBeCloseTo(100, 9);
    expect(onScreen(camera, CLEAR, 2048, 1024).x).toBeCloseTo(400, 9);
    // Half a step still fits, though without the space around it.
    expect(fitWhole(rect(0, 0, 600, 400), CLEAR, 16).zoom).toBe(0.5);
    expect(fitWhole(rect(0, 0, 64, 32), CLEAR, 16)).toEqual(fit(rect(0, 0, 64, 32), CLEAR, 16));
    // Only the whole map may do that. Any other target keeps to half steps.
    expect(fit(large, CLEAR, 16).zoom).toBe(0.5);
  });

  it("steps from the whole map's zoom to a half and on, and back no lower", () => {
    const steps = (from: number, by: 1 | -1, least: number) => {
      const seen = [from];
      for (let i = 0; i < 3; i++) seen.push(stepZoom(seen.at(-1) ?? 0, by, least));
      return seen;
    };
    expect(steps(0.17, 1, 0.17)).toEqual([0.17, 0.5, 1, 1.5]);
    expect(steps(1, -1, 0.17)).toEqual([1, 0.5, 0.17, 0.17]);
    expect(steps(1, -1, 0.5)).toEqual([1, 0.5, 0.5, 0.5]);
    expect(steps(5.5, 1, 0.5)).toEqual([5.5, 6, 6, 6]);
  });

  it("settles a pinch on whichever resting zoom is nearer, also below a half", () => {
    const settle = (zooms: number[], least: number) => zooms.map((z) => settleZoom(z, least));
    expect(settle([1.7, 1.8, 0.6, 9], 0.17)).toEqual([1.5, 2, 0.5, 6]);
    expect(settle([0.49, 0.34, 0.33, 0.18, 0.17], 0.17)).toEqual([0.5, 0.5, 0.17, 0.17, 0.17]);
    expect(settle([0.5], 0.5)).toEqual([0.5]);
  });

  it("knows on which axis there is anywhere to pan", () => {
    const room = (zoom: number, map = MAP) => hasRoom({ cx: 0, cy: 0, zoom }, map, CLEAR);
    expect(room(1)).toEqual({ across: true, down: true });
    expect(room(1, rect(0, 0, 640, 100))).toEqual({ across: true, down: false });
    // It fits exactly, and a rounding error is no room.
    expect(room(300 / 2048 + 1e-9, rect(0, 0, 2048, 1024))).toEqual({ across: false, down: false });
  });

  it("knows it can pan wherever the camera can go, also on a map that fits", () => {
    const down = (map: Rect, over: number, space: number) => {
      const [clear, area] = [rect(0, 0, 300, space), rect(0, -over, map.w, map.h + over)];
      const to = (cy: number) => keepOnMap({ cx: 0, cy, zoom: 1 }, map, clear, area).cy;
      const { down } = hasRoom({ cx: 0, cy: 0, zoom: 1 }, map, clear, area);
      expect(down).toBe(to(9000) - to(-9000) > 0.5);
      return down;
    };
    // 27 to spare on each side, and a head that needs 48 above.
    expect(down(rect(0, 0, 300, 340), 48, 394)).toBe(true);
    // Its middle already shows a head that needs less than that, and nothing at all needs none.
    expect(down(rect(0, 0, 300, 340), 20, 394)).toBe(false);
    expect(down(rect(0, 0, 300, 340), 27.3, 394)).toBe(false);
    expect(down(rect(0, 0, 300, 340), 0, 394)).toBe(false);
    expect(down(rect(0, 0, 300, 500), 0, 394)).toBe(true);
  });

  it("makes the smallest move that shows someone, and none when they are in view", () => {
    const camera = { cx: 200, cy: 200, zoom: 2 };
    expect(reveal(camera, rect(200, 200, 16, 16), CLEAR)).toEqual(camera);
    expect(reveal(camera, rect(320, 200, 16, 16), CLEAR)).toEqual({ ...camera, cx: 261 });
    expect(reveal(camera, rect(200, 48, 16, 16), CLEAR)).toEqual({ ...camera, cy: 98 });
    expect(reveal(camera, rect(0, 200, 400, 16), CLEAR)).toEqual(camera);
  });

  it("can't leave the map, and keeps a small one in the middle", () => {
    const far = { cx: 9000, cy: -9000, zoom: 2 };
    expect(keepOnMap(far, MAP, CLEAR)).toEqual({ cx: 565, cy: 50, zoom: 2 });
    expect(keepOnMap(far, rect(0, 0, 64, 480), CLEAR)).toEqual({ cx: 32, cy: 50, zoom: 2 });
  });

  it("rests beyond the map only as far as something is painted there", () => {
    const room = rect(0, -20, 645, 500);
    const at = (cx: number, cy: number, map = MAP, area = room) => {
      const kept = keepOnMap({ cx, cy, zoom: 2 }, map, CLEAR, area);
      return [kept.cx, kept.cy];
    };
    expect(at(9000, -9000)).toEqual([570, 30]);
    expect(at(-9000, 9000)).toEqual([75, 430]);
    expect(at(568, 35)).toEqual([568, 35]);
    // A map 90 tall fits in 100. Its middle stays allowed, and a head on top may be shown too.
    const low = rect(0, 0, 640, 90);
    const cy = (from: number, over: number) =>
      at(200, from, low, rect(0, -over, 640, 90 + over))[1];
    expect([cy(45, 9), cy(-9000, 9), cy(9000, 9)]).toEqual([45, 41, 45]);
    expect([cy(45, 30), cy(-9000, 30), cy(9000, 30)]).toEqual([45, 20, 45]);
  });

  it("pans by screen pixels, and says when it is at the edge", () => {
    const camera = { cx: 300, cy: 200, zoom: 2 };
    expect(pan(camera, MAP, CLEAR, 40, -20)).toEqual({ cx: 320, cy: 190, zoom: 2 });
    expect(pan(camera, MAP, CLEAR, 9000, 0)).toEqual({ cx: 565, cy: 200, zoom: 2 });
    expect(pan({ ...camera, cx: 565 }, MAP, CLEAR, 9000, 0)).toBeNull();
  });

  it("reads a wheel in pixels, lines or pages, and holds back a mouse's notch", () => {
    const read = (deltaMode: number, deltaY: number) =>
      readWheel({ deltaX: 3, deltaY, deltaMode }, 200);
    expect(read(0, -10)).toEqual({ dx: 3, dy: -10, zoomBy: Math.exp(0.1) });
    expect(read(1, 2)).toMatchObject({ dx: 48, dy: 32 });
    expect(read(2, 1)).toEqual({ dx: 600, dy: 200, zoomBy: Math.exp(-0.5) });
  });

  it("puts the map on whole screen pixels, but only at half steps", () => {
    for (const density of [1, 1.25, 1.5, 2]) {
      const corner = mapCorner(snap({ cx: 101.37, cy: 77.71, zoom: 1.5 }, CLEAR, density), CLEAR);
      for (const at of [corner.x * density, corner.y * density])
        expect(at).toBeCloseTo(Math.round(at), 9);
    }
    const moving = { cx: 101.37, cy: 77.71, zoom: 1.63 };
    expect(snap(moving, CLEAR, 2)).toBe(moving);
    const whole = { cx: 101.37, cy: 77.71, zoom: 0.17 };
    expect(snap(whole, CLEAR, 2)).toBe(whole);
  });
});

describe("What is under a point", () => {
  it("finds the same square at every zoom and offset", () => {
    for (const zoom of [0.07, 0.17, ...Array.from({ length: 12 }, (_, i) => (i + 1) / 2)])
      for (const [cx, cy] of [
        [0, 0],
        [133.25, 91.5],
        [640, 480],
      ] as const) {
        const camera = { cx, cy, zoom };
        for (const [x, y] of [
          [0, 0],
          [7, 5],
          [39, 29],
        ] as const) {
          const first = onScreen(camera, CLEAR, x * METATILE_PX, y * METATILE_PX);
          const size = METATILE_PX * zoom;
          expect(toSquare(camera, CLEAR, first.x + 0.1, first.y + 0.1)).toEqual({ x, y });
          expect(toSquare(camera, CLEAR, first.x + size - 0.1, first.y + size - 0.1)).toEqual({
            x,
            y,
          });
        }
      }
  });

  it("knows where a square is on the map", () => {
    expect(squareRect({ x: 3, y: 2 })).toEqual(rect(48, 32, 16, 16));
  });

  it("points from the edge of what is clear to a place beyond it", () => {
    const clear = rect(100, 0, 200, 100);
    // The middle is at 200 across and 50 down.
    const seen = [
      [900, 50],
      [200, -500],
      [0, 250],
      [220, 500],
    ].map(([x = 0, y = 0]) => edgePoint(clear, x, y, 10));
    const degrees = seen.map(({ angle }) => Math.round((angle * 180) / Math.PI));
    expect(degrees).toEqual([0, -90, 135, 87]);
    expect(seen.map(({ x, y }) => [Math.round(x), Math.round(y)])).toEqual([
      [290, 50],
      [200, 10],
      [160, 90],
      [202, 90],
    ]);
    // Too small for its margin, it stays in the middle.
    expect(edgePoint(rect(0, 0, 10, 10), 50, 5, 10)).toEqual({ x: 5, y: 5, angle: 0 });
  });

  it("keeps the spot under the pointer while zooming", () => {
    const start = { cx: 200, cy: 150, zoom: 2 };
    const spot = onScreen(start, CLEAR, 230, 170);
    const near = zoomAt(start, CLEAR, spot.x, spot.y, 1.5);
    expect(near.zoom).toBe(3.5);
    // Not only at the end: at every frame on the way there.
    for (const camera of [near, ...run(restAt(start), near).frames]) {
      const at = onScreen(camera, CLEAR, 230, 170);
      expect(Math.hypot(at.x - spot.x, at.y - spot.y)).toBeLessThan(0.01);
    }
    expect(zoomAt(start, CLEAR, 0, 0, 99).zoom).toBe(6);
    expect(zoomAt(start, CLEAR, 0, 0, -99).zoom).toBe(0.5);
    expect(zoomAt(start, CLEAR, 0, 0, -99, 0.17).zoom).toBe(0.17);
  });

  it("holds the nearest edge when the pointer is beside the map", () => {
    const camera = { cx: 32, cy: 32, zoom: 1 };
    const map = rect(0, 0, 64, 64);
    expect(nearestOnMap(camera, map, CLEAR, 0, 150)).toEqual({ x: 218, y: 150 });
    expect(nearestOnMap(camera, map, CLEAR, 400, 0)).toEqual({ x: 282, y: 108 });
  });
});

describe("How the camera moves", () => {
  const start = { cx: 200, cy: 150, zoom: 2 };
  const right = { ...start, cx: 400 };

  it("bends towards a new target without restarting", () => {
    let motion = restAt(start);
    for (let i = 0; i < 6; i++) motion = stepCamera(motion, right, 1 / 60, false);
    const { velocity, value } = motion[0];
    expect(velocity).toBeGreaterThan(0);
    // Turned back, it still carries on to the right for a moment.
    const next = stepCamera(motion, start, 1 / 1000, false);
    expect(next[0].value).toBeGreaterThan(value);
    expect(next[0].velocity).toBeGreaterThan(velocity * 0.8);
    expect(run(motion, start).frames.at(-1)).toEqual(start);
  });

  it("lets a pan join a movement under way", () => {
    const motion = stepCamera(restAt(start), right, 1 / 60, false);
    const moved = shift(motion, 30, -10);
    expect(moved[0].value).toBe(motion[0].value + 30);
    expect(moved[1].value).toBe(motion[1].value - 10);
    expect(moved.map((one) => one.velocity)).toEqual(motion.map((one) => one.velocity));
  });

  it("jumps to the end with reduced motion", () => {
    const { frames, motion } = run(restAt(start), { cx: 400, cy: 20, zoom: 3.5 }, true);
    expect(frames).toEqual([{ cx: 400, cy: 20, zoom: 3.5 }]);
    expect(motion.every((one) => one.settled)).toBe(true);
  });
});
