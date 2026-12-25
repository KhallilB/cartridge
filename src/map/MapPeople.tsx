import { Button } from "@kb.ui/react";
import { type KeyboardEvent, useRef } from "react";
import type { RecordRef } from "../outcome/model";
import { type MapLook, type MapMark, type MarkKind, markKey } from "./look";

const GROUPS: readonly (readonly [MarkKind, string])[] = [
  ["person", "People"],
  ["door", "Doors"],
  ["sign", "Signs"],
  ["item", "Hidden items"],
];

export interface MapPeopleProps {
  readonly look: MapLook;
  readonly pickedKey: string | null;
  /** Every listed map by its id. A door may lead to one that isn't. */
  readonly mapNames: ReadonlyMap<string, string>;
  /** `then` runs once it is picked, which can take an answer first. */
  readonly onPick: (mark: MapMark | null, then?: () => void) => void;
  readonly onGoTo: (mapId: string) => void;
  readonly onOpenRecord: (record: RecordRef) => void;
}

/** Everyone and everything on the open map, and more about whoever is picked. */
export function MapPeople(p: MapPeopleProps) {
  const { look, pickedKey, mapNames, onPick } = p;
  const pickedRow = useRef<HTMLButtonElement>(null);
  const groups = GROUPS.map(([kind, label]) => ({
    label,
    marks: look.marks.filter((mark) => mark.kind === kind),
  })).filter(({ marks }) => marks.length > 0);
  const picked = look.marks.find((mark) => markKey(mark) === pickedKey);
  const { leads_to: door = null, linked } = picked ?? {};
  const doorName = door !== null && door !== look.map.id && mapNames.get(door);

  const clearOnEscape = (e: KeyboardEvent<HTMLElement>) => {
    if (e.key !== "Escape" || !picked) return;
    e.preventDefault();
    onPick(null);
  };
  const onDetailsKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    // The focused button goes away with the pick, so its row takes the focus.
    if (e.key === "Escape") pickedRow.current?.focus();
    clearOnEscape(e);
  };
  const onListKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    clearOnEscape(e);
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const rows = [...e.currentTarget.querySelectorAll("button")];
    const at = rows.findIndex((row) => row === document.activeElement) + step;
    const next = groups.flatMap(({ marks }) => marks)[at];
    if (!next) return;
    onPick(next, () => {
      rows[at]?.focus();
      rows[at]?.scrollIntoView?.({ block: "nearest" });
    });
  };

  return (
    <>
      <h3 className="crt-map-heading crt-voice-names">On this map</h3>
      {groups.length === 0 && <p className="wb-empty">Nobody and nothing to pick.</p>}
      {groups.length > 0 && (
        <div className="crt-map-event-list" onKeyDown={onListKeyDown}>
          {groups.map(({ label, marks }) => (
            <section key={label}>
              <h4 className="crt-map-group">{label}</h4>
              <ul aria-label={label}>
                {marks.map((mark) => (
                  <li key={markKey(mark)}>
                    <button
                      ref={mark === picked ? pickedRow : null}
                      type="button"
                      aria-pressed={mark === picked}
                      className="crt-map-event-item"
                      onClick={() => onPick(mark)}
                    >
                      <span className="crt-voice-names">{mark.name}</span>
                      <span className="wb-palette-meta crt-voice-counts">
                        ({mark.x}, {mark.y})
                        {mark.leads_to !== null && mapNames.has(mark.leads_to)
                          ? ` · ${mapNames.get(mark.leads_to)}`
                          : ""}
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          ))}
        </div>
      )}
      <div className="crt-map-picked" aria-live="polite" onKeyDown={onDetailsKeyDown}>
        {picked && (
          <>
            <h3 className="crt-map-heading crt-voice-names">{picked.name}</h3>
            <p className="wb-palette-meta crt-voice-counts">
              {picked.x} across, {picked.y} down
            </p>
            {picked.note !== null && <p>{picked.note}</p>}
            {door !== null && doorName && (
              <Button size="sm" variant="secondary" onClick={() => p.onGoTo(door)}>
                Go to {doorName}
              </Button>
            )}
            {linked && (
              <Button size="sm" variant="secondary" onClick={() => p.onOpenRecord(linked)}>
                Open linked record
              </Button>
            )}
          </>
        )}
      </div>
    </>
  );
}
