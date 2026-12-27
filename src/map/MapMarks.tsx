import { type KeyboardEvent, type Ref, useMemo } from "react";
import { type MapMark, inReadingOrder, markKey } from "./look";
import { METATILE_PX } from "./mapModel";

export interface MapMarksProps {
  /** What the stage moves along with the map. Its own pixels are the map's. */
  readonly ref: Ref<HTMLDivElement>;
  readonly marks: readonly MapMark[];
  readonly pickedKey: string | null;
  /** What the agent suggests for someone, in words. */
  readonly suggested: ReadonlyMap<string, string>;
  readonly onPick: (mark: MapMark) => void;
  readonly onFocus: (mark: MapMark | null) => void;
  readonly onKeyDown: (e: KeyboardEvent) => void;
  readonly onMenu?: (mark: MapMark, x: number, y: number, opener: HTMLElement) => void;
}

const describe = (words: string | undefined) => (words ? { "aria-description": words } : {});
const isMenuKey = (e: KeyboardEvent) => e.key === "ContextMenu" || (e.shiftKey && e.key === "F10");

/** A button over each mark, for the keyboard and screen readers. The canvas draws what is seen. */
export function MapMarks({ ref, marks, pickedKey, suggested, ...on }: MapMarksProps) {
  const { onPick, onFocus, onKeyDown, onMenu } = on;
  const ordered = useMemo(() => inReadingOrder(marks), [marks]);
  return (
    <div ref={ref} className="crt-map-marks" onKeyDown={onKeyDown}>
      {ordered.map((mark) => (
        <button
          key={markKey(mark)}
          type="button"
          className="crt-map-mark"
          data-key={markKey(mark)}
          style={{ left: mark.x * METATILE_PX, top: mark.y * METATILE_PX }}
          aria-label={`${mark.name}, ${mark.x} across, ${mark.y} down`}
          {...describe(suggested.get(markKey(mark)))}
          aria-pressed={markKey(mark) === pickedKey}
          onClick={() => onPick(mark)}
          onContextMenu={(e) => {
            if (!onMenu) return;
            e.preventDefault();
            onMenu(mark, e.clientX, e.clientY, e.currentTarget);
          }}
          onKeyDown={(e) => {
            if (!onMenu || !isMenuKey(e)) return;
            e.preventDefault();
            e.stopPropagation();
            const rect = e.currentTarget.getBoundingClientRect();
            onMenu(mark, rect.left + rect.width / 2, rect.bottom, e.currentTarget);
          }}
          onFocus={() => onFocus(mark)}
          onBlur={({ target }) => {
            // Leaving the window also blurs, but the focus is still here for when you come back.
            if (document.activeElement !== target) onFocus(null);
          }}
        />
      ))}
    </div>
  );
}
