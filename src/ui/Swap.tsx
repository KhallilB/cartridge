import { type HTMLAttributes, useLayoutEffect, useRef } from "react";
import { swap } from "./slide";

/** A minus counts at the start or after a space. In "A-3" it only joins. */
const NUMBER = /^(|\D*\s)(-\d+)(\D*)$|^(\D*)(\d+)(\D*)$/;
const numberIn = (text: string) => {
  const [, before, below, after, start, above, end] = NUMBER.exec(text) ?? [];
  const number = below ?? above;
  return number === undefined
    ? null
    : { value: Number(number), around: `${before ?? start}#${after ?? end}` };
};

/** Which way a number went, when it is all that changed. */
function direction(was: string, now: string): number {
  const [from, to] = [numberIn(was), numberIn(now)];
  return from && to && from.around === to.around ? Math.sign(to.value - from.value) : 0;
}

export interface SwapProps extends HTMLAttributes<HTMLSpanElement> {
  /** Names what is shown. When it changes, the old leaves and the new arrives. */
  readonly value: string;
}

export function Swap({ value, children, className = "", ...rest }: SwapProps) {
  const box = useRef<HTMLSpanElement>(null);
  const inner = useRef<HTMLSpanElement>(null);
  const last = useRef<{ readonly value: string; readonly el: HTMLElement } | null>(null);
  useLayoutEffect(() => {
    const [before, el] = [last.current, inner.current];
    if (!el || !box.current) return;
    last.current = { value, el };
    if (before && before.value !== value)
      swap(box.current, before.el, el, direction(before.value, value));
  }, [value]);
  return (
    <span ref={box} className={`crt-swap ${className}`} {...rest}>
      <span key={value} ref={inner}>
        {children}
      </span>
    </span>
  );
}
