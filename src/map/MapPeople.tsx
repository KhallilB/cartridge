import { Button } from "@kb.ui/react";
import {
  type KeyboardEvent,
  type Ref,
  memo,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type { RecordRef } from "../outcome/model";
import { type MapLook, type MapMark, type MarkKind, markKey } from "./look";
import { type MapStore, useMapState } from "./mapStore";
import { groundAt, inWords } from "./place";

const GROUPS: readonly (readonly [MarkKind, string])[] = [
  ["person", "People"],
  ["door", "Doors"],
  ["sign", "Signs"],
  ["item", "Hidden items"],
];

/** Every listed map by its id. A door may lead to one that isn't. */
type MapNames = ReadonlyMap<string, string>;

export interface MapPeopleProps {
  readonly look: MapLook;
  readonly mapNames: MapNames;
  readonly onPick: (mark: MapMark) => void;
  readonly onMenu?: (mark: MapMark, x: number, y: number, opener: HTMLElement) => void;
}

const isMenuKey = (e: KeyboardEvent) => e.key === "ContextMenu" || (e.shiftKey && e.key === "F10");

/** Everyone and everything on the open map. The arrow keys only move along it. */
export function MapPeople({ onPick, onMenu, ...listed }: MapPeopleProps) {
  const latest = useRef({ onPick, onMenu });
  useLayoutEffect(() => {
    latest.current = { onPick, onMenu };
  });
  const [pick] = useState(() => (mark: MapMark) => latest.current.onPick(mark));
  const [menu] = useState(
    () => (mark: MapMark, x: number, y: number, opener: HTMLElement) =>
      latest.current.onMenu?.(mark, x, y, opener),
  );
  return <PeopleList {...listed} onPick={pick} onMenu={onMenu ? menu : undefined} />;
}

/** There can be hundreds, so they are drawn again only when they change. */
const PeopleList = memo(function PeopleList({ look, mapNames, onPick, onMenu }: MapPeopleProps) {
  const groups = GROUPS.map(([kind, label]) => ({
    label,
    marks: look.marks.filter((mark) => mark.kind === kind),
  })).filter(({ marks }) => marks.length > 0);

  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const rows = [...e.currentTarget.querySelectorAll("button")];
    const next = rows[rows.findIndex((row) => row === document.activeElement) + step];
    next?.focus();
    next?.scrollIntoView?.({ block: "nearest" });
  };

  return (
    <>
      <h3 className="crt-map-heading crt-voice-names">On this map</h3>
      {groups.length === 0 && <p className="wb-empty">Nobody and nothing to pick.</p>}
      <div onKeyDown={onKeyDown}>
        {groups.map(({ label, marks }) => (
          <section key={label}>
            <h4 className="crt-map-group">{label}</h4>
            <ul aria-label={label}>
              {marks.map((mark) => (
                <li key={markKey(mark)}>
                  <button
                    type="button"
                    data-key={markKey(mark)}
                    className="crt-map-event-item"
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
    </>
  );
});

export interface PickedMarkProps {
  readonly mark: MapMark;
  readonly look: MapLook;
  readonly store: MapStore;
  /** The open map, which a door on it can also lead to. */
  readonly mapId: string;
  readonly mapNames: MapNames;
  readonly backRef: Ref<HTMLButtonElement>;
  readonly onBack: () => void;
  readonly onGoTo: (mapId: string) => void;
  readonly onOpenRecord: (record: RecordRef, name: string) => void;
}

/** How long someone has to stand still before it is read out where. */
const STILL_MS = 500;

/** Where they are at every moment, which is read out only once they stand still. */
function Whereabouts({ mark, look, store }: Pick<PickedMarkProps, "mark" | "look" | "store">) {
  const at = useMapState(store, ({ drag }) => drag?.to) ?? mark;
  const words = inWords(at);
  const full = [mark.name, words, ...groundAt(look, at)].join(", ");
  const known = useRef(words);
  const [first] = useState(words);
  const [said, setSaid] = useState("");
  useEffect(() => {
    if (known.current === words) return;
    const timer = setTimeout(() => {
      known.current = words;
      setSaid(full);
    }, STILL_MS);
    return () => clearTimeout(timer);
  }, [words, full]);
  return (
    <>
      <p
        className="wb-palette-meta crt-voice-counts"
        aria-hidden={said !== "" || words !== first || undefined}
      >
        {words}
      </p>
      <p className="crt-sr-only">{said}</p>
    </>
  );
}

/** Whoever or whatever is picked, and the way back to the list. */
export function PickedMark({ mark, look, store, mapId, mapNames, ...on }: PickedMarkProps) {
  const { name, record, leads_to: door } = mark;
  const doorName = door !== null && door !== mapId && mapNames.get(door);
  return (
    <>
      <div className="crt-map-way">
        <Button ref={on.backRef} size="sm" variant="ghost" onClick={on.onBack}>
          ‹ On this map
        </Button>
        {record && (
          <Button size="sm" variant="ghost" onClick={() => on.onOpenRecord(record, name)}>
            Open record
          </Button>
        )}
      </div>
      <h3 className="crt-map-heading crt-voice-names">{name}</h3>
      <Whereabouts key={markKey(mark)} mark={mark} look={look} store={store} />
      {mark.note !== null && <p>{mark.note}</p>}
      {door !== null && doorName && (
        <Button size="sm" variant="secondary" onClick={() => on.onGoTo(door)}>
          Go to {doorName}
        </Button>
      )}
    </>
  );
}
