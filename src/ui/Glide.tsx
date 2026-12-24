import { useEffect, useLayoutEffect, useRef } from "react";
import { placeIn } from "./slide";

export interface GlideProps {
  /** Selects the one the mark sits behind, among everything in the same box. */
  readonly to: string;
  /** Follows the pointer and the keyboard from one match to the next. Otherwise the only match has it. */
  readonly follows?: boolean;
  readonly className?: string;
}

/** One mark for a whole list, which glides from row to row instead of blinking on and off. */
export function Glide({ to, follows = false, className = "" }: GlideProps) {
  const mark = useRef<HTMLDivElement>(null);
  const followed = useRef<Element | null>(null);

  const placed = useRef<Element | null>(null);
  const place = useRef((_moved: boolean) => {});
  place.current = (moved) => {
    const [el, box] = [mark.current, mark.current?.parentElement];
    if (!el || !box) return;
    const target = follows ? followed.current : box.querySelector(to);
    // Reading its place makes the browser lay the page out, so only when there is a new one.
    if (target === placed.current && !moved) return;
    placed.current = target;
    if (!(target instanceof HTMLElement) || !box.contains(target)) {
      delete el.dataset.shown;
      return;
    }
    const { x, y, width } = placeIn(target, box);
    const translate = `${x}px ${y}px`;
    Object.assign(el.style, { width: `${width}px`, height: `${target.offsetHeight}px` });
    if (el.dataset.shown === undefined && getComputedStyle(el).opacity === "0") {
      el.style.translate = translate;
      // Read back, so that it appears here instead of gliding in from its last place.
      void getComputedStyle(el).translate;
    }
    el.dataset.shown = "";
    el.style.translate = translate;
  };

  useLayoutEffect(() => place.current(false));
  useEffect(() => {
    const box = mark.current?.parentElement;
    if (!box || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => place.current(true));
    observer.observe(box);
    return () => observer.disconnect();
  }, []);
  useEffect(() => {
    const box = mark.current?.parentElement;
    if (!follows || !box) return;
    const aim = ({ target }: Event) => {
      const next = target instanceof Element ? target.closest(to) : null;
      if (next === followed.current) return;
      followed.current = next;
      place.current(false);
    };
    const drop = () => {
      followed.current = null;
      place.current(false);
    };
    const events = { pointerover: aim, focusin: aim, pointerleave: drop, focusout: drop };
    for (const [name, listener] of Object.entries(events)) box.addEventListener(name, listener);
    return () => {
      for (const [name, listener] of Object.entries(events))
        box.removeEventListener(name, listener);
    };
  }, [follows, to]);

  return <div ref={mark} className={`crt-glide ${className}`} aria-hidden="true" />;
}
