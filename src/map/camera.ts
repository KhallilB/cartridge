import { SPRINGS, type SpringState, stepSpring } from "../ui/springs";
import type { Square } from "./look";
import { METATILE_PX } from "./mapModel";

export type Rect = Readonly<Record<"x" | "y" | "w" | "h", number>>;
/** The map pixel at the centre of the clear space, which no panel covers, and a zoom. */
export type Camera = Readonly<Record<"cx" | "cy" | "zoom", number>>;

export const [ZOOM_MIN, ZOOM_MAX, ZOOM_STEP] = [0.5, 6, 0.5];

const between = (low: number, value: number, high: number) => Math.min(high, Math.max(low, value));

/** Down to a zoom that keeps pixels sharp. */
export const restZoom = (zoom: number) =>
  between(ZOOM_MIN, Math.floor(zoom / ZOOM_STEP) * ZOOM_STEP, ZOOM_MAX);

export const sameCamera = (a: Camera | null, b: Camera | null) =>
  a === b || (a?.cx === b?.cx && a?.cy === b?.cy && a?.zoom === b?.zoom);

export const sameRect = (a: Rect, b: Rect) =>
  a.x === b.x && a.y === b.y && a.w === b.w && a.h === b.h;
export const middle = ({ x, y, w, h }: Rect) => ({ x: x + w / 2, y: y + h / 2 });

/** Shows all of `target` with `pad` around it, as far as the smallest zoom allows. */
export function fit(target: Rect, clear: Rect, pad: number): Camera {
  const zoom = Math.min((clear.w - 2 * pad) / target.w, (clear.h - 2 * pad) / target.h);
  return { cx: target.x + target.w / 2, cy: target.y + target.h / 2, zoom: restZoom(zoom) };
}

/** Shows all of `map`. Too large for the smallest step, it alone may rest at a zoom below it. */
export function fitWhole(map: Rect, clear: Rect, pad: number): Camera {
  const exact = Math.min(clear.w / map.w, clear.h / map.h);
  const camera = fit(map, clear, pad);
  return exact < ZOOM_MIN ? { ...camera, zoom: exact } : camera;
}

/** One step in or out. `least` is the whole map's zoom when that is below the smallest step. */
export function stepZoom(zoom: number, by: 1 | -1, least: number): number {
  if (by > 0 && zoom < ZOOM_MIN) return ZOOM_MIN;
  return between(least, zoom + by * ZOOM_STEP, ZOOM_MAX);
}

/** Where a pinch ends: the nearest step, or the whole map when that is nearer than the smallest. */
export function settleZoom(zoom: number, least: number): number {
  if (zoom >= ZOOM_MIN) return restZoom(zoom + ZOOM_STEP / 2);
  return zoom - least < ZOOM_MIN - zoom ? least : ZOOM_MIN;
}

/** The smallest move that shows all of `target`, or its middle when it is too large. */
export function reveal(camera: Camera, target: Rect, clear: Rect): Camera {
  const along = (centre: number, from: number, size: number, space: number) => {
    const half = space / camera.zoom / 2;
    const [start, end] = [from + half, from + size - half];
    return end > start ? (start + end) / 2 : between(end, centre, start);
  };
  return {
    cx: along(camera.cx, target.x, target.w, clear.w),
    cy: along(camera.cy, target.y, target.h, clear.h),
    zoom: camera.zoom,
  };
}

/** How far the centre may go each way: to the edges of `room`, which is the map and what is painted
 * past it. A map that fits may always sit in the middle, and moves only to show the rest of `room`. */
function limits(zoom: number, map: Rect, clear: Rect, room: Rect) {
  const along = (side: "x" | "y", length: "w" | "h") => {
    const half = clear[length] / zoom / 2;
    const middle = map[side] + map[length] / 2;
    const [first, last] = [room[side] + half, room[side] + room[length] - half];
    const ends = last > first ? [first, last] : [between(last, middle, first)];
    if (map[length] <= 2 * half) ends.push(middle);
    return { low: Math.min(...ends), high: Math.max(...ends) };
  };
  return { across: along("x", "w"), down: along("y", "h") };
}

export function keepOnMap({ cx, cy, zoom }: Camera, map: Rect, clear: Rect, room = map): Camera {
  const { across, down } = limits(zoom, map, clear, room);
  return {
    cx: between(across.low, cx, across.high),
    cy: between(down.low, cy, down.high),
    zoom,
  };
}

/** Whether the camera can go anywhere each way. Half a pixel can't be seen. */
export function hasRoom({ zoom }: Camera, map: Rect, clear: Rect, room = map) {
  const { across, down } = limits(zoom, map, clear, room);
  const isSeen = ({ low, high }: typeof down) => (high - low) * zoom > 0.5;
  return { across: isSeen(across), down: isSeen(down) };
}

/** Moves by some screen pixels, up to the edges but never pulled back to them. Null when stuck. */
export function pan(
  camera: Camera,
  map: Rect,
  clear: Rect,
  dx: number,
  dy: number,
  room = map,
): Camera | null {
  const { cx, cy, zoom } = camera;
  const asked = { cx: cx + dx / zoom, cy: cy + dy / zoom, zoom };
  const kept = keepOnMap(asked, map, clear, room);
  const along = (from: number, to: number, edge: number) =>
    between(Math.min(from, edge), to, Math.max(from, edge));
  const next = { cx: along(cx, asked.cx, kept.cx), cy: along(cy, asked.cy, kept.cy), zoom };
  return sameCamera(next, camera) ? null : next;
}

/** The map pixel at a point on the stage. */
export const toMap = ({ cx, cy, zoom }: Camera, clear: Rect, px: number, py: number) => ({
  x: cx + (px - clear.x - clear.w / 2) / zoom,
  y: cy + (py - clear.y - clear.h / 2) / zoom,
});

/** Where the map's own corner is on the stage. */
export const mapCorner = ({ cx, cy, zoom }: Camera, clear: Rect) => ({
  x: clear.x + clear.w / 2 - cx * zoom,
  y: clear.y + clear.h / 2 - cy * zoom,
});

/** The point on the stage nearest to this one that the map covers. */
export function nearestOnMap(camera: Camera, map: Rect, clear: Rect, px: number, py: number) {
  const { x, y } = mapCorner(camera, clear);
  return {
    x: between(x, px, x + map.w * camera.zoom),
    y: between(y, py, y + map.h * camera.zoom),
  };
}

/** Adds `by` to the zoom. What is under the point stays there. */
export function zoomAt(
  camera: Camera,
  clear: Rect,
  px: number,
  py: number,
  by: number,
  least = ZOOM_MIN,
): Camera {
  const { x, y } = toMap(camera, clear, px, py);
  const zoom = between(least, camera.zoom + by, ZOOM_MAX);
  const left = camera.zoom / zoom;
  return { cx: x + (camera.cx - x) * left, cy: y + (camera.cy - y) * left, zoom };
}

/** Where the line from the middle of `clear` to a point beyond it comes `inset` from its edge, and
 * which way that points, in radians from the right. */
export function edgePoint(clear: Rect, px: number, py: number, inset: number) {
  const { x, y } = middle(clear);
  const [dx, dy] = [px - x, py - y];
  const along = (size: number, by: number) => Math.max(0, size / 2 - inset) / Math.abs(by);
  const by = Math.min(1, along(clear.w, dx || 1), along(clear.h, dy || 1));
  return { x: x + dx * by, y: y + dy * by, angle: Math.atan2(dy, dx) };
}

export function toSquare(camera: Camera, clear: Rect, px: number, py: number) {
  const { x, y } = toMap(camera, clear, px, py);
  return { x: Math.floor(x / METATILE_PX), y: Math.floor(y / METATILE_PX) };
}

/** One square of the map, in its own pixels. */
export const squareRect = ({ x, y }: Square): Rect => ({
  x: x * METATILE_PX,
  y: y * METATILE_PX,
  w: METATILE_PX,
  h: METATILE_PX,
});

export function around(a: Rect, b: Rect): Rect {
  const [x, y] = [Math.min(a.x, b.x), Math.min(a.y, b.y)];
  return { x, y, w: Math.max(a.x + a.w, b.x + b.w) - x, h: Math.max(a.y + a.h, b.y + b.h) - y };
}

/** Both places of a change, and all that is seen from them. In map pixels, as squares are 16 wide. */
export const changeRect = (from: Square, to: Square, reach: readonly Square[]): Rect =>
  [to, ...reach].map(squareRect).reduce(around, squareRect(from));

/** The part of `a` that is in `b`. */
export function within(a: Rect, b: Rect): Rect {
  const [x, y] = [Math.max(a.x, b.x), Math.max(a.y, b.y)];
  const [right, bottom] = [Math.min(a.x + a.w, b.x + b.w), Math.min(a.y + a.h, b.y + b.h)];
  return { x, y, w: Math.max(0, right - x), h: Math.max(0, bottom - y) };
}

export const grow = ({ x, y, w, h }: Rect, by: number): Rect => ({
  x: x - by,
  y: y - by,
  w: w + 2 * by,
  h: h + 2 * by,
});

/** Touching isn't enough, nor is a rounding error. */
export const overlaps = (a: Rect, b: Rect) =>
  Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x) > 0.01 &&
  Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y) > 0.01;

/** At a half step, moves the map onto whole screen pixels, so every square is drawn alike. */
export function snap(camera: Camera, clear: Rect, density: number): Camera {
  if (restZoom(camera.zoom) !== camera.zoom) return camera;
  const { x, y } = mapCorner(camera, clear);
  const off = (at: number) => (at - Math.round(at * density) / density) / camera.zoom;
  return { ...camera, cx: camera.cx + off(x), cy: camera.cy + off(y) };
}

const LINE_PX = 16;
/** One notch of a mouse wheel would zoom three times over. This is still at least one step. */
const MAX_PINCH = 50;

/** How far a wheel turned in screen pixels, and what a pinch with it multiplies the zoom by. */
export function readWheel(e: Pick<WheelEvent, "deltaX" | "deltaY" | "deltaMode">, page: number) {
  const unit = [1, LINE_PX, page][e.deltaMode] ?? 1;
  const [dx, dy] = [e.deltaX * unit, e.deltaY * unit];
  return { dx, dy, zoomBy: Math.exp(-between(-MAX_PINCH, dy, MAX_PINCH) / 100) };
}

/** The moving camera. Its centre is kept in screen pixels, or a zoom would drift off its point. */
export type Motion = readonly [x: SpringState, y: SpringState, zoom: SpringState];

/** A spring that has nowhere to go. */
export const still = (value: number): SpringState => ({ value, velocity: 0, settled: true });
const goal = ({ cx, cy, zoom }: Camera) => [cx * zoom, cy * zoom, zoom] as const;

export function restAt(camera: Camera): Motion {
  const [x, y, zoom] = goal(camera);
  return [still(x), still(y), still(zoom)];
}

export function seen([x, y, zoom]: Motion): Camera {
  return { cx: x.value / zoom.value, cy: y.value / zoom.value, zoom: zoom.value };
}

/** Moves what is seen by some screen pixels at once. A movement under way carries on. */
export const shift = ([x, y, zoom]: Motion, dx: number, dy: number): Motion => [
  { ...x, value: x.value + dx },
  { ...y, value: y.value + dy },
  zoom,
];

export function stepCamera(motion: Motion, to: Camera, dt: number, reduced: boolean): Motion {
  const [x, y, zoom] = goal(to);
  const step = (state: SpringState, end: number) =>
    stepSpring(state, end, SPRINGS.settle, dt, reduced);
  return [step(motion[0], x), step(motion[1], y), step(motion[2], zoom)];
}
