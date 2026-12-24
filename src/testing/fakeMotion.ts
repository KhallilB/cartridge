import { vi } from "vitest";

export interface Played {
  readonly el: Element;
  readonly frames: readonly Keyframe[];
  readonly delay: number;
  currentTime: number | null;
  /** Ends it, as the browser would once it has run. */
  readonly finish: () => void;
}

const sizeOf = (el: HTMLElement) => `${el.offsetWidth}x${el.offsetHeight}`;

/** jsdom draws nothing, so it has neither of these. Undo it with `vi.unstubAllGlobals`. */
export function stubMotion() {
  let running: Played[] = [];
  const observers = new Set<{ report: () => void }>();
  const animate = function (this: Element, frames: Keyframe[], timing: KeyframeAnimationOptions) {
    let resolve = () => {};
    const finished = new Promise<void>((done) => {
      resolve = done;
    });
    const delay = timing.delay ?? 0;
    const stopAt = (time: number | null) => {
      running = running.filter((other) => other !== animation);
      animation.currentTime = time;
    };
    const animation = {
      el: this,
      frames,
      delay,
      finished,
      currentTime: 0 as number | null,
      cancel: () => stopAt(null),
      finish: () => {
        stopAt(delay + Number(timing.duration));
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
      readonly sizes = new Map<HTMLElement, string>();
      constructor(readonly tell: () => void) {
        observers.add(this);
      }
      observe(el: HTMLElement) {
        this.sizes.set(el, "0x0");
      }
      unobserve(el: HTMLElement) {
        this.sizes.delete(el);
      }
      disconnect() {
        this.sizes.clear();
      }
      report() {
        const changed = [...this.sizes].filter(([el, size]) => sizeOf(el) !== size);
        for (const [el] of changed) this.sizes.set(el, sizeOf(el));
        if (changed.length > 0) this.tell();
      }
    },
  );
  return {
    running: (el?: Element | null) => running.filter((one) => !el || one.el === el),
    /** Lays the page out, which tells an observer only when what it watches changed size. */
    layout: () => {
      for (const observer of [...observers]) observer.report();
    },
    restore: () => void Reflect.deleteProperty(Element.prototype, "animate"),
  };
}

export interface FakePlace {
  readonly top?: number;
  readonly left?: number;
  readonly width?: number;
  readonly height?: number;
}

/** Gives elements a place and a size, as jsdom has no layout. */
export function stubPlaces(placeOf: (el: HTMLElement) => FakePlace) {
  const read = (key: keyof FakePlace) =>
    function (this: HTMLElement) {
      return placeOf(this)[key] ?? 0;
    };
  vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(read("top"));
  vi.spyOn(HTMLElement.prototype, "offsetLeft", "get").mockImplementation(read("left"));
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockImplementation(read("width"));
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(read("height"));
}

/** Rows of a list below each other, 30 high, in a list as high as its rows. */
export function placeInList(el: HTMLElement): { readonly top: number; readonly height: number } {
  const rows = (list: Element | null) =>
    [...(list?.children ?? [])].filter((one) => one.matches("li:not([inert])"));
  if (el.matches("li")) return { top: rows(el.parentElement).indexOf(el) * 30, height: 30 };
  return { top: 0, height: rows(el).length * 30 };
}
