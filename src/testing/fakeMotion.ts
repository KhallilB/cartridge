import { vi } from "vitest";

export interface Played {
  readonly el: Element;
  readonly frames: readonly Keyframe[];
  currentTime: number | null;
  /** Ends it, as the browser would once it has run. */
  readonly finish: () => void;
}

/** jsdom draws nothing, so it has neither of these. Undo it with `vi.unstubAllGlobals`. */
export function stubMotion() {
  let running: Played[] = [];
  const watched = new Map<object, () => void>();
  const animate = function (this: Element, frames: Keyframe[]) {
    let resolve = () => {};
    const finished = new Promise<void>((done) => {
      resolve = done;
    });
    const stop = () => {
      running = running.filter((other) => other !== animation);
      animation.currentTime = null;
    };
    const animation = {
      el: this,
      frames,
      finished,
      currentTime: 0 as number | null,
      cancel: stop,
      finish: () => {
        stop();
        resolve();
      },
    };
    running.push(animation);
    return animation;
  };
  Object.assign(Element.prototype, { animate });
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(readonly tell: () => void) {}
      observe() {
        watched.set(this, this.tell);
      }
      unobserve() {}
      disconnect() {
        watched.delete(this);
      }
    },
  );
  return {
    running: (el?: Element | null) => running.filter((one) => !el || one.el === el),
    /** Tells every observer that sizes changed. */
    resize: () => {
      for (const tell of [...watched.values()]) tell();
    },
    restore: () => void Reflect.deleteProperty(Element.prototype, "animate"),
  };
}

/** Gives elements a place, as jsdom has no layout. */
export function stubPlaces(placeOf: (el: HTMLElement) => { top?: number; left?: number }) {
  const read = (key: "top" | "left") =>
    function (this: HTMLElement) {
      return placeOf(this)[key] ?? 0;
    };
  vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(read("top"));
  vi.spyOn(HTMLElement.prototype, "offsetLeft", "get").mockImplementation(read("left"));
}
