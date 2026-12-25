import {
  type KeyboardEvent,
  type MouseEvent,
  type Ref,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
} from "react";
import { prefersReducedMotion } from "../ui/motionPreference";
import {
  type Camera,
  type Motion,
  type Rect,
  ZOOM_MIN,
  fitWhole,
  hasRoom,
  keepOnMap,
  nearestOnMap,
  pan,
  restAt,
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
import { watchHand } from "./hand";
import { type MapMark, markKey } from "./look";
import { type DecodedMapImage, METATILE_PX } from "./mapModel";
import type { MapStore } from "./mapStore";
import { type Scene, paintArt, paintMap, watchColour, watchDensity } from "./paint";

const FIT_PAD = 8;
/** How long after the last wheel event the hand counts as gone. */
const LET_GO_MS = 150;
/** How long the wheel may turn during a pinch before it counts as over, if the fingers don't move. */
const LOST_MS = 2000;
const ARROWS: Readonly<Record<string, readonly [number, number]>> = {
  ArrowLeft: [-1, 0],
  ArrowRight: [1, 0],
  ArrowUp: [0, -1],
  ArrowDown: [0, 1],
};

/** Owns what moves: the camera and its frame loop. React only hears where it comes to rest. */
function createStage(canvas: HTMLCanvasElement, box: HTMLElement, store: MapStore, mapId: string) {
  let scene: Scene | null = null;
  let map: Rect = { x: 0, y: 0, w: 0, h: 0 };
  let clear: Rect = map;
  let density = 1;
  let target: Camera | null = null;
  let motion: Motion | null = null;
  let shown: Camera | null = null;
  let raf = 0;
  let last: number | null = null;
  let hand: ReturnType<typeof setTimeout> | undefined;
  /** Moved by hand, and not yet at rest. */
  let loose = false;
  /** Fingers are known to be down, so a pause is not the end. */
  let pinching = false;
  let lost: ReturnType<typeof setTimeout> | undefined;
  /** How much more a pan has gone a way the map can move than a way it can't. */
  let lead = 0;
  let anchor = { x: 0, y: 0 };

  const whole = () => fitWhole(map, clear, FIT_PAD);
  const least = () => Math.min(ZOOM_MIN, whole().zoom);

  const draw = () => {
    if (!scene || !motion) return;
    shown = snap(seen(motion), clear, density);
    paintMap(canvas, scene, shown, clear, density);
  };
  const tick = (now: number) => {
    raf = 0;
    if (!motion || !target) return;
    const dt = last === null ? 1 / 60 : (now - last) / 1000;
    motion = stepCamera(motion, target, dt, prefersReducedMotion());
    draw();
    const moving = motion.some((one) => !one.settled);
    last = moving ? now : null;
    if (moving) wake();
  };
  const wake = () => {
    if (raf === 0) raf = requestAnimationFrame(tick);
  };
  /** Bends the movement towards `next`, which is where the camera will rest. */
  const aim = (next: Camera) => {
    target = next;
    store.dispatch({ type: "rest", mapId, camera: next, least: least() });
    if (motion) return wake();
    motion = restAt(next);
    draw();
  };
  const free = () => store.dispatch({ type: "follow", follow: "free" });
  const zoomTo = (zoom: number, { x, y }: typeof anchor) => {
    if (!target) return;
    const next = zoomAt(target, clear, x, y, zoom - target.zoom);
    aim(zoom < ZOOM_MIN ? whole() : keepOnMap(next, map, clear));
  };
  /** The fingers of a pinch are there, or known to be gone. */
  const found = () => {
    clearTimeout(lost);
    lost = undefined;
  };
  /** After a pan or a pinch: rests at the nearest sharp zoom, around the same spot. */
  const letGo = () => {
    clearTimeout(hand);
    found();
    pinching = false;
    lead = 0;
    if (!loose || !target) return;
    loose = false;
    zoomTo(settleZoom(target.zoom, least()), anchor);
  };
  const hold = () => {
    clearTimeout(hand);
    loose = true;
    if (!pinching) hand = setTimeout(letGo, LET_GO_MS);
    free();
    wake();
  };

  /** Follows the hand at once, and takes along any movement under way. */
  const drag = (dx: number, dy: number) => {
    // The end of a pinch can go missing, which would otherwise keep the wheel for good.
    if (pinching) lost ??= setTimeout(letGo, LOST_MS);
    // A pan can start before a pinch has come to rest.
    if (!pinching && target && target.zoom !== store.getSnapshot().camera?.zoom) letGo();
    const next = target && pan(target, map, clear, dx, dy);
    if (!next || !target || !motion) return;
    const { cx, cy, zoom } = target;
    motion = shift(motion, (next.cx - cx) * zoom, (next.cy - cy) * zoom);
    target = next;
    hold();
  };
  const pinch = (by: number, clientX: number, clientY: number, held: boolean) => {
    // WebKit sends no wheel for a pinch it reports itself, so that one is over.
    if (pinching && !held) letGo();
    pinching = held;
    found();
    if (!motion) return;
    const now = seen(motion);
    const at = canvas.getBoundingClientRect();
    // Beside the map there is nothing to hold on to, and zooming there would push it away.
    anchor = nearestOnMap(now, map, clear, clientX - at.left, clientY - at.top);
    const next = zoomAt(now, clear, anchor.x, anchor.y, now.zoom * (by - 1), least());
    if (next.zoom === now.zoom) return;
    target = next;
    motion = restAt(next);
    hold();
  };

  /** Merely reaching an edge doesn't count, and nor does a stray step halfway through a pan. */
  const takes = (dx: number, dy: number) => {
    if (pinching || !target) return pinching;
    const room = hasRoom(target, map, clear);
    const further = Math.abs(dx) - Math.abs(dy);
    const goes = further > 0 ? room.across : room.down;
    const strays = !goes && loose && lead >= 0;
    lead = goes ? Math.max(0, lead) + Math.abs(further) : lead - Math.abs(further);
    return goes || strays;
  };

  /** After a new size or version: keeps your view, or fits the whole map again. */
  const place = () => {
    if (!scene || !clear.w || !clear.h) return;
    letGo();
    const { follow, camera } = store.getSnapshot();
    const held = target ?? camera;
    aim(follow === "whole" || !held ? whole() : keepOnMap(held, map, clear));
  };
  const measure = () => {
    if (!box.clientWidth || !box.clientHeight) return;
    clear = { x: 0, y: 0, w: box.clientWidth, h: box.clientHeight };
    density = window.devicePixelRatio || 1;
    place();
  };
  const sizes = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
  sizes?.observe(box);
  const watches = [
    watchDensity(measure),
    watchColour(canvas, draw),
    watchHand(box, { takes, pan: drag, pinch, letGo }),
  ];
  measure();

  return {
    show(next: Scene) {
      const { width: w, height: h } = next.art;
      const resized = map.w !== w || map.h !== h;
      scene = next;
      map = { x: 0, y: 0, w, h };
      if (resized) place();
      else wake();
    },
    /** Keeps the whole map in view, or stops doing so. Nothing else rests below half a step. */
    follow(on: boolean) {
      letGo();
      if (on) store.dispatch({ type: "follow", follow: "whole" });
      else if (target && target.zoom >= ZOOM_MIN) free();
      if (on && target) aim(whole());
    },
    zoom(by: 1 | -1) {
      letGo();
      if (!target) return;
      free();
      const middle = { x: clear.x + clear.w / 2, y: clear.y + clear.h / 2 };
      zoomTo(stepZoom(target.zoom, by, least()), middle);
    },
    /** A quarter of what is in view, each time. */
    nudge([across, down]: readonly [number, number]) {
      letGo();
      const next = target && pan(target, map, clear, (across * clear.w) / 4, (down * clear.h) / 4);
      if (!next) return;
      free();
      aim(next);
    },
    reveal(mark: MapMark) {
      letGo();
      if (target) aim(reveal(target, squareRect(mark), clear));
    },
    squareAt(clientX: number, clientY: number) {
      const at = canvas.getBoundingClientRect();
      return shown && toSquare(shown, clear, clientX - at.left, clientY - at.top);
    },
    stop() {
      letGo();
      cancelAnimationFrame(raf);
      sizes?.disconnect();
      for (const stop of watches) stop();
    },
  };
}
type Stage = ReturnType<typeof createStage>;
export type MapStageHandle = Pick<Stage, "follow" | "zoom" | "reveal">;

export interface MapStageProps {
  readonly ref?: Ref<MapStageHandle>;
  readonly mapId: string;
  readonly name: string;
  readonly image: DecodedMapImage;
  readonly marks: readonly MapMark[];
  readonly pickedKey: string | null;
  readonly store: MapStore;
  /** Picked with the keyboard, or cleared. */
  readonly onPick: (mark: MapMark | null) => void;
  readonly onSquare: (x: number, y: number) => void;
}

/** One canvas the size of its space, and one camera over the map. Give each map its own `key`. */
export function MapStage(p: MapStageProps) {
  const { ref, mapId, name, image, marks, pickedKey, store, onPick } = p;
  const box = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const stage = useRef<Stage | null>(null);
  const art = useMemo(() => paintArt(image), [image]);
  const picked = marks.find((mark) => markKey(mark) === pickedKey);

  useLayoutEffect(() => {
    if (!canvas.current || !box.current) return;
    const mine = createStage(canvas.current, box.current, store, mapId);
    stage.current = mine;
    return () => mine.stop();
  }, [mapId, store]);
  useLayoutEffect(() => stage.current?.show({ art, marks, picked }), [art, marks, picked]);
  useImperativeHandle(ref, () => stage.current as MapStageHandle);

  const onClick = (e: MouseEvent) => {
    const at = stage.current?.squareAt(e.clientX, e.clientY);
    if (at) p.onSquare(at.x, at.y);
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      // Escape goes back one level: clear the pick first, close the panel next time.
      if (!picked) return;
      e.preventDefault();
      return onPick(null);
    }
    const arrow = ARROWS[e.key];
    if (!arrow) return;
    e.preventDefault();
    if (e.shiftKey) return stage.current?.nudge(arrow);
    const at = marks.findIndex((mark) => mark === picked);
    const next = marks[at < 0 ? 0 : (at + arrow[0] + arrow[1] + marks.length) % marks.length];
    if (!next) return;
    onPick(next);
    stage.current?.reveal(next);
  };

  return (
    <div ref={box} className="crt-map-stage">
      <canvas
        ref={canvas}
        tabIndex={0}
        className="crt-map-canvas"
        aria-label={`Map of ${name}, ${image.widthPx / METATILE_PX} by ${image.heightPx / METATILE_PX} squares`}
        aria-keyshortcuts="Shift+ArrowUp Shift+ArrowDown Shift+ArrowLeft Shift+ArrowRight"
        onClick={onClick}
        onKeyDown={onKeyDown}
      />
    </div>
  );
}
