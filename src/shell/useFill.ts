import { useLayoutEffect, useRef } from "react";
import { prefersReducedMotion } from "../ui/motionPreference";
import { SPRINGS, type SpringState, stepSpring } from "../ui/springs";
import type { Fill, Filled } from "./fill";
import { type Box, floatingChat, hasFillRoom, mixBoxes } from "./layout";
import { DOCK_ID, DRAWER_ID, handleId } from "./useWorkspaceLayout";

export interface FillRequest {
  readonly fill: Fill | undefined;
  readonly full: boolean;
  /** How wide the side panel is in its own place, and what its borders take of that. */
  readonly rest: number;
  readonly edges: number;
  /** Whether the panel stays open. If not, it leaves altogether. */
  readonly open: boolean;
  /** What the chat has beside it in its own place. */
  readonly left: number;
  readonly right: number;
}

const SIDES = [
  ["left", "x"],
  ["top", "y"],
  ["width", "w"],
  ["height", "h"],
] as const;
const byId = (id: string) => document.getElementById(id);
const still = (value: number): SpringState => ({ value, velocity: 0, settled: true });

/** Moves the panel over the others and the chat over the panel, and back, with one spring.
 *  In a narrow window the chat fades out where it is, and in where it goes. */
function createMover(space: HTMLElement, drawer: HTMLElement) {
  const chat = space.querySelector<HTMLElement>(":scope > .ws-centre");
  let asked: FillRequest | null = null;
  let filled: Filled | null = null;
  let spring = still(0);
  let raf = 0;
  let last: number | null = null;
  /** It began in a narrow window, and has not ended since. */
  let fades = false;

  const draw = () => {
    if (!asked) return;
    const { fill, open, rest, edges, left, right } = asked;
    const [w, h] = [space.clientWidth, space.clientHeight];
    const at = Math.min(1, Math.max(0, spring.value));
    const own: Box = { x: left, y: 0, w: w - left - right, h };
    // In a narrow window the panel lies over the chat, which then moves while it can't be seen.
    const isNarrow = filled !== null && edges > 0;
    const isFading = filled !== null && fades;
    const isUnder = isNarrow && at < 0.5;
    const shown = Math.abs(2 * at - 1);
    const box = filled && mixBoxes(own, filled.float, isNarrow ? Number(!isUnder) : at);
    const from = open ? rest : 0;
    // Written together, as the chat would lose its scroll if it were laid out in between.
    if (filled) space.dataset.filled = filled.full ? "over" : "back";
    else delete space.dataset.filled;
    drawer.style.width = filled ? `${from + (w - from) * at}px` : "";
    if (chat) {
      for (const [name, side] of SIDES) chat.style[name] = box ? `${box[side]}px` : "";
      chat.style.zIndex = isUnder ? "0" : "";
      chat.style.opacity = isFading ? `${shown}` : "";
      chat.style.pointerEvents = isFading && shown < 0.5 ? "none" : "";
    }
    fill?.set(filled, at);
  };
  /** Everything gets its last size here. From then on only the wrappers move. */
  const place = () => {
    if (!asked) return;
    const { full, rest, edges } = asked;
    const [w, h] = [space.clientWidth, space.clientHeight];
    asked.fill?.setRoom(hasFillRoom(w, h, asked.fill.hasRoom()));
    const float = floatingChat(w, h);
    const wide = w - edges;
    fades = edges > 0 || (fades && !spring.settled);
    filled = full || spring.value !== 0 ? { full, rest: rest - edges, wide, float, space } : null;
    draw();
  };
  const tick = (now: number) => {
    raf = 0;
    const dt = last === null ? 1 / 60 : (now - last) / 1000;
    const end = asked?.full ? 1 : 0;
    spring = stepSpring(spring, end, SPRINGS.settle, dt, prefersReducedMotion());
    last = spring.settled ? null : now;
    if (spring.settled) return place();
    draw();
    raf = requestAnimationFrame(tick);
  };
  return {
    ask(next: FillRequest) {
      asked = next;
      const end = next.full ? 1 : 0;
      if (prefersReducedMotion()) spring = still(end);
      else if (spring.value !== end && raf === 0) raf = requestAnimationFrame(tick);
      place();
    },
    resize: place,
    stop: () => cancelAnimationFrame(raf),
  };
}

/** Lets the side panel fill the window while `full`, whatever is in it. */
export function useFill(request: FillRequest): void {
  const { fill, full, rest, edges, open, left, right } = request;
  const mover = useRef<ReturnType<typeof createMover> | null>(null);
  useLayoutEffect(() => {
    const drawer = byId(DRAWER_ID);
    if (!drawer?.parentElement) return;
    const mine = createMover(drawer.parentElement, drawer);
    mover.current = mine;
    const sizes = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(mine.resize);
    sizes?.observe(drawer.parentElement);
    return () => {
      sizes?.disconnect();
      mine.stop();
    };
  }, []);
  useLayoutEffect(
    () => mover.current?.ask({ fill, full, rest, edges, open, left, right }),
    [fill, full, rest, edges, open, left, right],
  );
  // What is covered can't be used, so it must not keep the focus either.
  const wasFull = useRef(false);
  useLayoutEffect(() => {
    const drawer = byId(DRAWER_ID);
    // Back in a narrow window, the panel lies over the chat.
    const chat = wasFull.current && open && edges > 0 && drawer?.parentElement;
    wasFull.current = full;
    const covered = full
      ? [DOCK_ID, handleId(DRAWER_ID), handleId(DOCK_ID)].map(byId)
      : [chat ? chat.querySelector(":scope > .ws-centre") : null];
    if (covered.some((el) => el?.contains(document.activeElement))) drawer?.focus();
  }, [full, open, edges]);
}
