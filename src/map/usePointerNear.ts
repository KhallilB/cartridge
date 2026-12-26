import { useEffect } from "react";
import { DRAWER_ID } from "../shell/useWorkspaceLayout";
import type { MapStore } from "./mapStore";

/** How long after a finger is gone the click of its tap can still come. */
const TAP_MS = 350;
const ARRIVES = ["pointerover", "pointermove", "pointerdown"] as const;

/** Whether what opens another tool would take something from under a pointer there. A full window
 * ends then too, so the chat and the editor over the map count as well. The rail never moves. */
function isNear(target: EventTarget | null, isFull: boolean) {
  const panel = document.getElementById(DRAWER_ID);
  const area = isFull ? panel?.parentElement : panel;
  return target instanceof Node && area?.contains(target) === true;
}

/** Tells the map while a pointer is over its panel. */
export function usePointerNear(store: MapStore, isMapShown: boolean): void {
  useEffect(() => {
    if (!isMapShown) return;
    let lifted = 0;
    const tell = (on: boolean) => {
      clearTimeout(lifted);
      lifted = 0;
      store.dispatch({ type: "near", on });
    };
    const onArrive = ({ target }: Event) => tell(isNear(target, store.getSnapshot().full));
    // A mouse that leaves the window goes to nothing. So does a finger that is lifted.
    const onOut = ({ relatedTarget, pointerType }: PointerEvent) => {
      if (relatedTarget === null && pointerType !== "touch") tell(false);
    };
    const wait = () => {
      clearTimeout(lifted);
      lifted = window.setTimeout(tell, TAP_MS, false);
    };
    const onLift = ({ pointerType }: PointerEvent) => pointerType === "touch" && wait();
    // Scrolling cancels the pointer, but the finger is still there.
    const onScroll = () => lifted > 0 && wait();
    const stop = new AbortController();
    const on = { capture: true, passive: true, signal: stop.signal };
    for (const name of ARRIVES) document.addEventListener(name, onArrive, on);
    document.addEventListener("pointerout", onOut, on);
    document.addEventListener("pointerup", onLift, on);
    document.addEventListener("pointercancel", onLift, on);
    document.addEventListener("touchmove", onScroll, on);
    return () => {
      stop.abort();
      // Closed under the pointer, the map may never hear that it left.
      tell(false);
    };
  }, [store, isMapShown]);
}
