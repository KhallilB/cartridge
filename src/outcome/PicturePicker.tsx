import { Popover } from "@kb.ui/react";
import {
  type KeyboardEvent,
  type RefObject,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { Glide } from "../ui/Glide";
import { Sprite } from "./Sprite";
import type { NameEntry } from "./model";
import { type PictureSource, usePictures } from "./usePictures";
import "./picturePicker.css";

/** Longer lists stay lists of names, which can be searched. */
export const MAX_GRID_PICTURES = 100;
const COLUMNS = 4;
const STEPS: Readonly<Record<string, number>> = {
  ArrowLeft: -1,
  ArrowRight: 1,
  ArrowUp: -COLUMNS,
  ArrowDown: COLUMNS,
  Home: Number.NEGATIVE_INFINITY,
  End: Number.POSITIVE_INFINITY,
};

interface PictureGridProps {
  readonly label: string;
  readonly set: string;
  readonly names: readonly NameEntry[];
  readonly value: number;
  readonly source: PictureSource;
  readonly onPick: (value: number) => void;
}

function PictureGrid(
  p: PictureGridProps & { readonly first: RefObject<HTMLButtonElement | null> },
) {
  const { names, value, first } = p;
  const { client, projectId, rev } = p.source;
  const ids = names.map((entry) => entry.value);
  const pictures = usePictures(client, projectId, rev, p.set, ids);
  const [current, setCurrent] = useState(() => Math.max(0, ids.indexOf(value)));
  useLayoutEffect(() => {
    first.current?.scrollIntoView?.({ block: "center" });
  }, [first]);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = STEPS[event.key];
    if (step === undefined) return;
    event.preventDefault();
    const last = names.length - 1;
    const to = Number.isFinite(step) ? current + step : step < 0 ? 0 : last;
    const cell = event.currentTarget.querySelectorAll<HTMLElement>("[role=option]")[to];
    if (!cell) return;
    cell.focus({ preventScroll: true });
    cell.scrollIntoView?.({ block: "nearest" });
  };

  return (
    <div
      // biome-ignore lint/a11y/useSemanticElements: a select can't show pictures.
      role="listbox"
      tabIndex={-1}
      aria-label={p.label}
      className="crt-picture-grid"
      style={{ gridTemplateColumns: `repeat(${COLUMNS}, minmax(0, 1fr))` }}
      onKeyDown={onKeyDown}
    >
      {names.map((entry, i) => {
        const picture = pictures.get(entry.value);
        return (
          <button
            key={entry.value}
            ref={i === current ? first : undefined}
            type="button"
            className="crt-press"
            // biome-ignore lint/a11y/useSemanticElements: an option needs a select around it.
            role="option"
            aria-selected={entry.value === value}
            tabIndex={i === current ? 0 : -1}
            onFocus={() => setCurrent(i)}
            onClick={() => p.onPick(entry.value)}
          >
            {picture !== null && <Sprite image={picture} scale={1} />}
            <span>{entry.name}</span>
          </button>
        );
      })}
      <Glide to='[aria-selected="true"]' />
    </div>
  );
}

export interface PicturePickerProps extends PictureGridProps {
  readonly error?: string;
  readonly readOnly: boolean;
}

/** A value chosen by looking at its pictures instead of reading a list. */
export function PicturePicker({ error, readOnly, ...grid }: PicturePickerProps) {
  const { label, names, value, onPick } = grid;
  const errorId = useId();
  const [open, setOpen] = useState(false);
  const first = useRef<HTMLButtonElement>(null);
  // Locking closes it for good. Otherwise it would open again by itself once unlocked.
  if (open && readOnly) setOpen(false);
  const name = names.find((entry) => entry.value === value)?.name ?? `${value}, Unknown`;
  return (
    <>
      <Popover open={open} onOpenChange={(next) => setOpen(next && !readOnly)}>
        <Popover.Trigger
          className="crt-picture-control"
          aria-label={`${label}: ${name}`}
          aria-disabled={readOnly || undefined}
          aria-invalid={error ? true : undefined}
          aria-describedby={error ? errorId : undefined}
        >
          <span>{name}</span>
        </Popover.Trigger>
        <Popover.Content
          title="Choose a picture"
          container={document.body}
          initialFocus={first}
          data-theme="dark"
          className="crt-picture-popover"
        >
          <Popover.Body>
            <PictureGrid
              {...grid}
              first={first}
              onPick={(next) => {
                onPick(next);
                setOpen(false);
              }}
            />
          </Popover.Body>
        </Popover.Content>
      </Popover>
      {error && (
        <p id={errorId} className="kb-select-error">
          {error}
        </p>
      )}
    </>
  );
}
