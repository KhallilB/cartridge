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
      store.dispatch({ type: "near", on });
    };
    const onArrive = ({ target, pointerType }: PointerEvent) => {
      const near = isNear(target, store.getSnapshot().full);
      // Another finger can still be on the panel. The last one to lift lets go.
      if (near || pointerType !== "touch") tell(near);
    };
    // A mouse that leaves the window goes to nothing. So does a finger whose pointer ends.
    const onOut = ({ relatedTarget, pointerType }: PointerEvent) => {
      if (relatedTarget === null && pointerType !== "touch") tell(false);
    };
    const onLift = ({ touches }: TouchEvent) => {
      if (touches.length > 0) return;
      clearTimeout(lifted);
      lifted = window.setTimeout(tell, TAP_MS, false);
    };
    const stop = new AbortController();
    const on = { capture: true, passive: true, signal: stop.signal };
    const hearLift = (from: GlobalEventHandlers) => {
      from.addEventListener("touchend", onLift, on);
      from.addEventListener("touchcancel", onLift, on);
    };
    for (const name of ARRIVES) document.addEventListener(name, onArrive, on);
    document.addEventListener("pointerout", onOut, on);
    hearLift(document);
    // Taken out of the page, what a finger is on is all that still hears it lift.
    document.addEventListener("touchstart", (e) => hearLift(e.target as HTMLElement), on);
    return () => {
      stop.abort();
      // Closed under the pointer, the map may never hear that it left.
      tell(false);
    };
  }, [store, isMapShown]);
}
