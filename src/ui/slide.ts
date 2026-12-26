import { prefersReducedMotion } from "./motionPreference";
import { SPRINGS, type SpringName, type SpringState, springAfter, springPath } from "./springs";

/**
 * Movement that is only drawn. The page is already in its new state when any of this starts, so
 * nothing waits for it, and the browser runs it without laying the page out again.
 */
export interface Point {
  readonly x: number;
  readonly y: number;
}
export interface Place extends Point {
  readonly width: number;
}

interface Box extends Place {
  readonly height: number;
}
/** Which part of the way a copy fades over, as one in so many. */
const FADES_AT = 4;

interface Flight {
  readonly animation: Animation;
  readonly x: SpringState;
  readonly y: SpringState;
  readonly spring: SpringName;
  readonly delayMs: number;
}
const flights = new WeakMap<Element, Flight>();
const arrivals = new WeakMap<Element, Animation>();

const FRAME_MS = 1000 / 60;
/** Nobody can see less than this, in pixels and as a part of a whole movement. */
const UNSEEN_PX = 0.1;
const UNSEEN_PART = 0.004;
const at = (value: number, velocity = 0): SpringState => ({ value, velocity, settled: false });
const move = (x: number, y: number) => `${x}px ${y}px`;
const canMove = (el: Element) => typeof el.animate === "function" && !prefersReducedMotion();
const timeOf = ({ currentTime }: Animation) => (currentTime === null ? null : Number(currentTime));

/** An element's place inside `box`, without the movement it is in. */
export function placeIn(el: HTMLElement, box: HTMLElement): Place {
  let [x, y] = [0, 0];
  let step: Element | null = el;
  while (step instanceof HTMLElement && step !== box) {
    x += step.offsetLeft;
    y += step.offsetTop;
    step = step.offsetParent;
  }
  return { x, y, width: el.offsetWidth };
}

export interface SlideOptions {
  readonly delayMs?: number;
  /** Takes over the movement of this one, which it replaces. */
  readonly insteadOf?: Element | null;
}

/** Moves an element here from where it was. One already moving keeps its speed. */
export function slide(el: Element, from: Point, spring: SpringName, options: SlideOptions = {}) {
  if (!canMove(el)) return;
  const { delayMs = 0, insteadOf } = options;
  const flight = flights.get(insteadOf ?? el);
  const time = flight ? timeOf(flight.animation) : null;
  let [x, y] = [at(0), at(0)];
  if (flight && time !== null) {
    const seconds = Math.max(0, time - flight.delayMs) / 1000;
    x = springAfter(flight.x, SPRINGS[flight.spring], seconds);
    y = springAfter(flight.y, SPRINGS[flight.spring], seconds);
  }
  flight?.animation.cancel();
  x = at(x.value + from.x, x.velocity);
  y = at(y.value + from.y, y.velocity);
  const [xs = [], ys = []] = [x, y].map((axis) => springPath(axis, SPRINGS[spring], UNSEEN_PX));
  const frames = Array.from({ length: Math.max(xs.length, ys.length) }, (_, i) => ({
    translate: move(xs[i] ?? 0, ys[i] ?? 0),
  }));
  const animation = el.animate(frames, {
    duration: (frames.length - 1) * FRAME_MS,
    delay: delayMs,
    fill: "backwards",
  });
  flights.set(el, { animation, x, y, spring, delayMs });
}

/** Runs `frame` as `left` springs from 1 to 0. */
function play(
  el: Element,
  spring: SpringName,
  frame: (left: number) => Keyframe,
  delayMs = 0,
): Animation {
  const frames = springPath(at(1), SPRINGS[spring], UNSEEN_PART).map(frame);
  // A leaver has to stay gone until it is removed. An arrival ends where it already is.
  const fill = el.classList.contains("crt-leaving") ? "forwards" : "backwards";
  return el.animate(frames, { duration: (frames.length - 1) * FRAME_MS, delay: delayMs, fill });
}

const visible = (opacity: number) => Math.min(1, Math.max(0, opacity));

export type Leaving =
  /** Fades where it is. */
  | "fade"
  /** Up and away, like the cartridge's clear sheets: it was never taken in. */
  | "lift"
  /** Down into what is below it, because that took it in. */
  | "sink";
const TRAVEL = { fade: 0, lift: -24, sink: 16 } as const;
/** How long the rest waits for it to be out of the way. */
export const CLEARS_MS = { fade: 0, lift: 100, sink: 100 } as const;

/** Draws an element that was just removed until it has gone. Nobody can press, focus or hear it. */
function putBack(el: HTMLElement, box: HTMLElement) {
  el.inert = true;
  el.setAttribute("aria-hidden", "true");
  el.classList.add("crt-leaving");
  box.append(el);
}
const putBackAt = (el: HTMLElement, box: HTMLElement, { x, y, width }: Place) => {
  putBack(el, box);
  Object.assign(el.style, { left: `${x}px`, top: `${y}px`, width: `${width}px` });
};
const removeAfter = (el: Element, animation: Animation | undefined) => {
  const remove = () => el.remove();
  void animation?.finished.then(remove, remove);
};

/** Takes away at once what is still leaving `box`, and returns it. */
export function clearLeaving(box: Element): HTMLElement | null {
  const leaving = [...box.querySelectorAll<HTMLElement>(":scope > .crt-leaving")];
  for (const el of leaving) el.remove();
  return leaving[0] ?? null;
}

/** An element that was just removed slides from `was` to `into`, and goes once it is there. */
export function mergeInto(el: HTMLElement, box: HTMLElement, was: Place, into: Point) {
  if (!canMove(el)) return;
  putBackAt(el, box, { ...was, ...into });
  slide(el, { x: was.x - into.x, y: was.y - into.y }, "press");
  removeAfter(el, flights.get(el)?.animation);
}

/** A copy of something shrinks into what it now belongs to, and is gone. Returns what ends it. */
export function fly(el: HTMLElement, box: HTMLElement, from: Box, to: Box): () => void {
  if (!canMove(el)) return () => {};
  putBackAt(el, box, from);
  el.style.height = `${from.height}px`;
  const size = to.height / from.height;
  const flying = play(el, "arrive", (left) => ({
    translate: move((to.x - from.x) * (1 - left), (to.y - from.y) * (1 - left)),
    scale: `${1 + (size - 1) * (1 - left)}`,
    // Whole for most of the way, and gone as it lands.
    opacity: visible(FADES_AT * left),
  }));
  removeAfter(el, flying);
  return () => el.remove();
}

export function leave(el: HTMLElement, box: HTMLElement, was: Place, how: Leaving) {
  if (!canMove(el)) return;
  putBackAt(el, box, was);
  if (how !== "fade")
    play(el, "arrive", (left) => ({ translate: move(0, TRAVEL[how] * (1 - left)) }));
  // Gone halfway, before what comes after it moves into its place.
  const fading = play(el, how === "fade" ? "press" : "settle", (left) => ({
    opacity: visible(2 * left - 1),
  }));
  removeAfter(el, fading);
}

const JOIN_TRAVEL = 6;
/** Its neighbours need about this long to be out of its place. */
const JOIN_MS = 100;

/** Something new appears between its neighbours, once they have made room. */
export function join(el: Element, delayMs = 0) {
  if (!canMove(el)) return;
  const frame = (left: number) => ({
    opacity: visible(1 - left),
    translate: move(0, -JOIN_TRAVEL * left),
  });
  play(el, "arrive", frame, delayMs + JOIN_MS);
}

const SWAP_TRAVEL = 4;

/**
 * The old one is gone before the new one shows, so they are never read over each other. `up` is 1
 * when a number rose, -1 when it fell and 0 when it is not a number.
 */
export function swap(box: HTMLElement, old: HTMLElement, now: HTMLElement, up: number) {
  clearLeaving(box);
  if (!canMove(now)) return;
  const arriving = arrivals.get(old);
  const time = arriving ? timeOf(arriving) : null;
  const left = time === null ? 0 : springAfter(at(1), SPRINGS.arrive, time / 1000).value;
  const shown = visible(1 - 2 * left);
  if (shown > 0) {
    putBack(old, box);
    const leaving = play(old, "arrive", (left) => ({
      opacity: visible(shown * (2 * left - 1)),
      translate: move(0, -SWAP_TRAVEL * up * (1 - left)),
    }));
    removeAfter(old, leaving);
  }
  arrivals.set(
    now,
    play(now, "arrive", (left) => ({
      opacity: visible(1 - 2 * left),
      translate: move(0, SWAP_TRAVEL * up * left),
    })),
  );
}
