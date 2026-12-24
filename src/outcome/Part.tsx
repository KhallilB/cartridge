import type { ReactNode } from "react";
import { Swap } from "../ui/Swap";
import type { Highlight } from "./useHighlight";
import "./result.css";

/** What pressing or pointing at a part of the result does to the value behind it. */
export interface PartLinks {
  /** The value's name, or null when it can't be changed here. */
  readonly labelOf: (field: string) => string | null;
  readonly highlight: Highlight;
  /** True while a save or refresh finishes, when parts stay but open nothing. */
  readonly paused: boolean;
  readonly onOpen: (field: string) => void;
}

interface PartProps {
  readonly field: string | null;
  /** What it shows, in words. */
  readonly text: string;
  readonly links?: PartLinks;
  readonly className: string;
  /** Whether it differs from before the change, or undefined when nothing is compared. */
  readonly changed?: boolean;
  readonly children: ReactNode;
}

export function Part({ field, text, links, className, changed, children }: PartProps) {
  const shared = {
    className: `crt-result-part crt-press ${className}`,
    "data-same": changed === false || undefined,
    "data-changed": changed || undefined,
  };
  const label = field === null ? null : links?.labelOf(field);
  if (!links || field === null || !label) return <span {...shared}>{children}</span>;
  return (
    <button
      type="button"
      {...shared}
      data-pointed={links.highlight.has(field) || undefined}
      aria-disabled={links.paused || undefined}
      aria-label={`${text}, change ${label.toLowerCase()}`}
      onPointerEnter={() => links.highlight.onHover(field)}
      onPointerLeave={() => links.highlight.onHover(null)}
      onFocus={() => links.highlight.onFocus(field)}
      onBlur={() => links.highlight.onFocus(null)}
      onClick={() => links.paused || links.onOpen(field)}
    >
      {children}
    </button>
  );
}

interface TextProps {
  readonly children: string;
  readonly changed?: boolean;
}

/** Its plate shows once it differs. */
export const Text = ({ children, changed }: TextProps) => (
  <Swap
    value={children}
    className="crt-result-text crt-result-plate"
    data-changed={changed || undefined}
  >
    {children}
  </Swap>
);
