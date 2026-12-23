import { type HTMLAttributes, useLayoutEffect, useRef } from "react";
import { swap } from "./slide";

const NUMBER = /^(\D*)(\d+)(\D*)$/;

/** Which way a number went, when it is all that changed. */
function direction(was: string, now: string): number {
  const [, before, from, after] = NUMBER.exec(was) ?? [];
  const [, start, to, end] = NUMBER.exec(now) ?? [];
  if (from === undefined || before !== start || after !== end) return 0;
  return Math.sign(Number(to) - Number(from));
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
