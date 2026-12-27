import type { Hand } from "./hand";

/** What a press takes along once it moves. It ends once, one way or the other. */
export interface Carry {
  readonly move: (clientX: number, clientY: number) => void;
  readonly end: () => void;
  readonly cancel: () => void;
}

/** A press that moves less than this is a click. */
const CLICK_PX = 4;

type Point = Readonly<Record<"clientX" | "clientY", number>>;
const isClick = (from: Point, to: Point) =>
  Math.hypot(to.clientX - from.clientX, to.clientY - from.clientY) < CLICK_PX;
interface Press extends Point {
  readonly pointerId: number;
  /** Where it is by now. */
  last: Point;
  /** What was under it when it came down, should it move. */
  readonly take: () => Carry | null;
  /** Undefined until it has moved far enough, and null once it takes nothing along any more. */
  carry?: Carry | null;
}
/** The two fingers of a pinch, by their ids. */
type Fingers = Map<number, Point>;
const spanOf = (fingers: Fingers) => {
  const [a, b] = [...fingers.values()];
  return a && b ? Math.max(1, Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY)) : 1;
};

/**
 * Follows one pointer over the map. `find` sees what is under it as it comes down. Two fingers
 * `pinch`, and whatever the first one took along goes back. The one that stays takes the map.
 */
export function watchPress(
  canvas: HTMLElement,
  find: (at: Point) => () => Carry | null,
  { pinch, letGo, pan }: Pick<Hand, "pinch" | "letGo"> & { readonly pan: (at: Point) => Carry },
) {
  let press: Press | null = null;
  let fingers: Fingers | null = null;
  let wasDrag = false;
  /** Where the last press came down, also one that takes nothing along. */
  let began: Point | null = null;
  /** The Escape that ended a drag is still down. */
  let isHeld = false;

  const cancel = () => {
    const carry = press?.carry;
    // It stays pressed. One that hasn't moved yet can still be a click.
    if (press && carry) press.carry = null;
    carry?.cancel();
  };
  /** It takes nothing along from here on, and is no click either. */
  const end = () => {
    cancel();
    wasDrag = true;
    if (press) press.carry = null;
  };
  const onDown = (e: PointerEvent) => {
    const { pointerId, clientX, clientY, button, ctrlKey } = e;
    if (fingers) return;
    if (press && press.pointerId !== pointerId) {
      if (e.pointerType !== "touch") return;
      const { last } = press;
      fingers = new Map([
        [press.pointerId, last],
        [pointerId, { clientX, clientY }],
      ]);
      end();
      press = null;
      return;
    }
    cancel();
    press = null;
    wasDrag = false;
    began = { clientX, clientY };
    // With Ctrl, macOS opens a menu and never tells of the release.
    if (button !== 0 || ctrlKey) return;
    const at = { clientX, clientY };
    press = { pointerId, ...at, last: at, take: find(at) };
    // jsdom has no capture.
    canvas.setPointerCapture?.(pointerId);
  };
  const moveTo = ({ pointerId, clientX, clientY }: PointerEvent) => {
    if (press?.pointerId !== pointerId) return;
    press.last = { clientX, clientY };
    if (press.carry === undefined) {
      if (isClick(press, { clientX, clientY })) return;
      wasDrag = true;
      press.carry = null;
      press.carry = press.take();
    }
    press.carry?.move(clientX, clientY);
  };
  const pinchTo = ({ pointerId, clientX, clientY }: PointerEvent) => {
    if (!fingers?.has(pointerId)) return;
    const was = spanOf(fingers);
    fingers.set(pointerId, { clientX, clientY });
    const [a, b] = [...fingers.values()];
    // WebKit tells of a pinch by itself.
    if (!a || !b || "GestureEvent" in window) return;
    const [x, y] = [(a.clientX + b.clientX) / 2, (a.clientY + b.clientY) / 2];
    pinch(spanOf(fingers) / was, x, y, true);
  };
  const onLost = ({ pointerId }: PointerEvent) => {
    if (fingers?.delete(pointerId)) {
      const [stays] = fingers;
      fingers = null;
      letGo();
      if (stays) {
        const [pointerId, at] = stays;
        press = { pointerId, ...at, last: at, take: () => pan(at) };
      }
      return;
    }
    if (press?.pointerId !== pointerId) return;
    end();
    press = null;
  };
  // Without a button down, its release went missing.
  const onMove = (e: PointerEvent) => {
    if (e.buttons === 0) return onLost(e);
    pinchTo(e);
    moveTo(e);
  };
  const onUp = (e: PointerEvent) => {
    if (press?.pointerId !== e.pointerId) return onLost(e);
    moveTo(e);
    const { carry } = press;
    press = null;
    carry?.end();
  };
  // Before anyone else hears it, as it is one step on its own.
  const onKey = (e: KeyboardEvent) => {
    if (!e.repeat) isHeld = false;
    if (e.key !== "Escape") return;
    const isDrag = Boolean(press?.carry);
    if (press && !e.repeat) end();
    // Whoever is picked is what it is for otherwise.
    if (!isDrag && !isHeld) return;
    isHeld = true;
    e.preventDefault();
    e.stopPropagation();
  };
  canvas.addEventListener("pointerdown", onDown);
  canvas.addEventListener("pointermove", onMove);
  canvas.addEventListener("pointerup", onUp);
  canvas.addEventListener("pointercancel", onLost);
  canvas.addEventListener("lostpointercapture", onLost);
  window.addEventListener("keydown", onKey, { capture: true });
  window.addEventListener("blur", cancel);
  return {
    cancel,
    /** The same, and a press that hasn't moved yet is no click any more. */
    end: () => {
      if (press) end();
    },
    /** Whether the click that just came ends a drag, or began somewhere else. */
    wasDrag: (at: Point) => wasDrag || (began !== null && !isClick(began, at)),
    stop() {
      cancel();
      canvas.removeEventListener("pointerdown", onDown);
      canvas.removeEventListener("pointermove", onMove);
      canvas.removeEventListener("pointerup", onUp);
      canvas.removeEventListener("pointercancel", onLost);
      canvas.removeEventListener("lostpointercapture", onLost);
      window.removeEventListener("keydown", onKey, { capture: true });
      window.removeEventListener("blur", cancel);
    },
  };
}
