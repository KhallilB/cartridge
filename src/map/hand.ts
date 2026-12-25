import { readWheel } from "./camera";

/** What a wheel or a trackpad asks of the map. */
export interface Hand {
  /** Whether the map takes a pan that way. If not, the panel behind scrolls. */
  readonly takes: (dx: number, dy: number) => boolean;
  readonly pan: (dx: number, dy: number) => void;
  /** `held` while fingers are known to be down, so that a pause is not the end. */
  readonly pinch: (by: number, clientX: number, clientY: number, held: boolean) => void;
  readonly letGo: () => void;
}

/** WebKit's own trackpad pinch, which the web standard leaves out. */
type PinchEvent = Event & { scale: number; clientX: number; clientY: number };
const GESTURES = ["gesturestart", "gesturechange", "gestureend"];

/** Reads the wheel and the trackpad over an element, until it is stopped. */
export function watchHand(box: HTMLElement, hand: Hand): () => void {
  let scale = 1;
  const onWheel = (e: WheelEvent) => {
    const { dx, dy, zoomBy } = readWheel(e, box.clientHeight);
    if (!e.ctrlKey && !hand.takes(dx, dy)) return;
    e.preventDefault();
    if (e.ctrlKey) hand.pinch(zoomBy, e.clientX, e.clientY, false);
    else hand.pan(dx, dy);
  };
  const onGesture = (raw: Event) => {
    raw.preventDefault();
    const e = raw as PinchEvent;
    const changed = e.type === "gesturechange";
    // A new pinch also ends one whose own end never came.
    if (changed) hand.pinch(e.scale / scale, e.clientX, e.clientY, true);
    else hand.letGo();
    scale = changed ? e.scale : 1;
  };
  // React's own wheel handler can't stop the panel behind from scrolling.
  box.addEventListener("wheel", onWheel, { passive: false });
  for (const name of GESTURES) box.addEventListener(name, onGesture);
  window.addEventListener("blur", hand.letGo);
  return () => {
    box.removeEventListener("wheel", onWheel);
    for (const name of GESTURES) box.removeEventListener(name, onGesture);
    window.removeEventListener("blur", hand.letGo);
  };
}
