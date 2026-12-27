import { Button, Combobox, type ComboboxProps, Select, type SurfaceState } from "@kb.ui/react";
import { type KeyboardEvent, useLayoutEffect, useMemo, useRef, useState } from "react";
import { FIELD_RENDERERS } from "../inspector/fieldRenderers";
import { type FieldValue, fieldValuesEqual } from "../inspector/model";
import type { FieldAvailability, FieldDescriptor } from "../ipc/types";
import { ActionTooltip } from "../ui/ActionTooltip";
import { MAX_GRID_PICTURES, PicturePicker } from "./PicturePicker";
import { type NameEntry, type OutcomeNote, numberIn, shownValue } from "./model";
import { showRow } from "./showRow";
import type { Highlight } from "./useHighlight";
import type { PictureSource } from "./usePictures";

export type ValueSource = "you" | "agent";

/** Longer name lists can be searched. */
const LONG_LIST = 15;
const CONTROL =
  '.kb-select-control, .crt-picture-control, input:not([aria-hidden]), [role="switch"]';

/** Readies a row for a new value: a list opens, and text is selected so typing replaces it. */
export function openControl(row: HTMLElement) {
  const control = row.querySelector<HTMLElement>(CONTROL);
  // The browser would centre the row even when it is already in sight.
  control?.focus({ preventScroll: true });
  showRow(row);
  if (control instanceof HTMLInputElement) control.select();
  row
    .querySelector<HTMLElement>(".kb-select-control, .crt-picture-control, .kb-combobox-trigger")
    ?.click();
}

interface NamedValueProps {
  readonly label: string;
  readonly value: number;
  readonly names: readonly NameEntry[];
  readonly error?: string;
  readonly readOnly: boolean;
  readonly surfaceState: SurfaceState;
  readonly onPick: (value: number) => void;
}

const foldCase = (text: string) => text.trim().toLowerCase();

/** Selects the current name, so typing starts a new search. A half-typed search is left alone. */
const selectName = (input: EventTarget | null, name: string) => {
  if (!(input instanceof HTMLInputElement) || input.value !== name) return;
  if (input.selectionStart === input.selectionEnd) input.select();
};

/**
 * Two keys Combobox gets wrong. Enter with nothing highlighted would submit the form, so it picks
 * the exact name, or the only match. Escape on a closed list blanks it, so it drops a search or
 * goes on to the panel.
 */
const fixKeys = (event: KeyboardEvent<HTMLDivElement>, name: string, dropSearch: () => void) => {
  const { target, currentTarget, key, repeat } = event;
  if (!(target instanceof HTMLInputElement)) return;
  const open = target.getAttribute("aria-expanded") === "true";
  if (key === "Enter" && open && !target.getAttribute("aria-activedescendant")) {
    event.preventDefault();
    event.stopPropagation();
    const list = document.getElementById(target.getAttribute("aria-controls") ?? "");
    const matches = [...(list?.querySelectorAll<HTMLElement>('[role="option"]') ?? [])];
    const exact = matches.filter((option) => {
      const label = option.querySelector(".kb-combobox-option-label")?.textContent ?? "";
      return foldCase(label) === foldCase(target.value);
    });
    const [match, ...others] = exact.length > 0 ? exact : matches;
    if (others.length === 0) match?.click();
  }
  if (key !== "Escape" || open) return;
  event.stopPropagation();
  if (target.value !== name) {
    event.preventDefault();
    dropSearch();
    return;
  }
  currentTarget.dispatchEvent(
    new window.KeyboardEvent("keydown", { key, repeat, bubbles: true, cancelable: true }),
  );
};

type SearchableListProps = Pick<ComboboxProps, "label" | "options" | "error" | "readOnly"> & {
  readonly value: string;
  readonly onPick: (value: string) => void;
};

/** One choice from a list long enough to search by typing. */
export function SearchableList({ options, value, onPick, ...rest }: SearchableListProps) {
  const [search, setSearch] = useState<{ readonly over: string; readonly text: string } | null>(
    null,
  );
  const name = options.find((option) => option.value === value)?.label ?? "";
  // Leaving, or a new value, drops the search. Otherwise a cleared box would look like no value.
  if (search && search.over !== name) setSearch(null);
  const hasPicked = useRef(false);
  useLayoutEffect(() => {
    if (hasPicked.current) selectName(document.activeElement, name);
    hasPicked.current = false;
  });
  return (
    <Combobox
      {...rest}
      options={options}
      value={value}
      onValueChange={(next) => {
        // Clearing the search box is not a choice, and neither is the value it already has.
        if (next === null) return;
        hasPicked.current = true;
        if (next !== value) onPick(next);
      }}
      container={document.body}
      size="sm"
      inputValue={search?.text ?? name}
      onInputValueChange={(text) => setSearch({ over: name, text })}
      onKeyDownCapture={(event) => fixKeys(event, name, () => setSearch(null))}
      onBlur={() => setSearch(null)}
      onFocus={(event) => selectName(event.target, name)}
      onClick={(event) => selectName(event.target, name)}
    />
  );
}

function NamedValue({ value, names, onPick, surfaceState, ...rest }: NamedValueProps) {
  const options = useMemo(() => {
    const listed = names.map((entry) => ({ value: String(entry.value), label: entry.name }));
    if (names.some((entry) => entry.value === value)) return listed;
    return [{ value: String(value), label: `${value}, Unknown` }, ...listed];
  }, [names, value]);
  const shared = { ...rest, options, value: String(value) };
  const pick = (next: string) => onPick(Number(next));
  if (names.length > LONG_LIST) return <SearchableList {...shared} onPick={pick} />;
  // Inside the pane, a list would scroll it on opening, and lie under its footer.
  return (
    <Select
      {...shared}
      onValueChange={(next) => next !== null && pick(next)}
      surfaceState={surfaceState}
      container={document.body}
    />
  );
}

export interface ValueRowProps {
  /** Labelled and limited as this record shows it. */
  readonly field: FieldDescriptor;
  readonly base: FieldValue | undefined;
  readonly value: FieldValue;
  readonly names?: readonly NameEntry[];
  readonly pictures?: PictureSource;
  readonly notes: readonly OutcomeNote[];
  readonly error?: string;
  readonly source: ValueSource;
  readonly locked: boolean;
  readonly highlight: Highlight;
  readonly onChange: (field: string, value: FieldValue) => void;
  readonly onRawError?: (field: string, error: string | null) => void;
}

export function ValueRow(p: ValueRowProps) {
  const { field, base, value, names, error, locked, highlight, onChange } = p;
  const row = useRef<HTMLDivElement>(null);
  const changed = base !== undefined && !fieldValuesEqual(base, value);
  const surfaceState = !changed ? "default" : p.source === "agent" ? "proposed" : "committed";
  const number = numberIn(value);
  const old = shownValue(base, names, field);
  const pictureSet = field.display?.picture;

  const named = names &&
    number !== null && {
      label: field.label,
      value: number,
      names,
      error,
      readOnly: locked || field.constraints.readonly,
      onPick: (next: number) => onChange(field.name, { ...value, value: next } as FieldValue),
    };

  /** The pressed button goes away with the change, so the control takes its focus. */
  const replace = (next: FieldValue) => {
    onChange(field.name, next);
    p.onRawError?.(field.name, null);
    row.current?.querySelector<HTMLElement>(CONTROL)?.focus();
  };

  const multiline = field.field_type.kind === "bitset" || field.field_type.kind === "list";

  return (
    <div
      ref={row}
      className="crt-value-row"
      data-field={field.name}
      data-state={surfaceState}
      data-multiline={multiline ? "true" : undefined}
      data-invalid={error ? true : undefined}
      data-locked={locked || undefined}
      data-pointed={highlight.has(field.name) || undefined}
      data-glide={highlight.at === field.name || undefined}
      onPointerEnter={() => highlight.onHover(field.name)}
      onPointerLeave={() => highlight.onHover(null)}
      onFocus={() => highlight.onFocus(field.name)}
      onBlur={() => highlight.onFocus(null)}
      onKeyUp={({ key, currentTarget }) => key === "Tab" && showRow(currentTarget)}
    >
      <span className="crt-value-label" aria-hidden="true">
        {field.label}
      </span>
      <div className="crt-value-control">
        {named && p.pictures && pictureSet && named.names.length <= MAX_GRID_PICTURES ? (
          <PicturePicker {...named} set={pictureSet} source={p.pictures} />
        ) : named ? (
          <NamedValue {...named} surfaceState={surfaceState} />
        ) : (
          FIELD_RENDERERS[field.field_type.kind]({
            field,
            value,
            base,
            error,
            readOnly: locked,
            surfaceState,
            onChange: (next) => onChange(field.name, next),
            onRawError: p.onRawError,
          })
        )}
      </div>
      {changed && base && (
        <span className="crt-value-undo" data-value={shownValue(value, names, field)}>
          <ActionTooltip label={`Put back to ${old}`}>
            <button
              type="button"
              className="crt-value-old"
              disabled={locked}
              aria-label={`Put ${field.label.toLowerCase()} back to ${old}`}
              onClick={() => replace(base)}
            >
              <span aria-hidden="true">↺ </span>
              {old}
            </button>
          </ActionTooltip>
        </span>
      )}
      {p.notes.map(({ text, offer }) => (
        <output key={text} className="crt-value-note">
          {text}{" "}
          {offer && (
            <button type="button" disabled={locked} onClick={() => replace(offer.value)}>
              {offer.label}
            </button>
          )}
        </output>
      ))}
    </div>
  );
}

type SavedRowProps = Pick<ValueRowProps, "field" | "base" | "value" | "names">;

/** A value once it is saved: a plain label, with what it was. */
export function SavedRow({ field, base, value, names }: SavedRowProps) {
  const changed = base !== undefined && !fieldValuesEqual(base, value);
  return (
    <div className="crt-value-row" data-field={field.name} data-state="committed">
      <span className="crt-value-label">{field.label}</span>
      <span className="crt-value-saved crt-filled">
        <span>{shownValue(value, names, field)}</span>
        {changed && <span className="crt-value-was">was {shownValue(base, names, field)}</span>}
      </span>
    </div>
  );
}

export interface AvailabilityRowProps {
  readonly field: FieldDescriptor;
  readonly availability: Exclude<FieldAvailability, { readonly state: "stored" }>;
  readonly value?: FieldValue;
  readonly names?: readonly NameEntry[];
  readonly locked: boolean;
  readonly onEnable?: (field: string, value: FieldValue) => void;
}

/** Honest matte-stone row for values that can be stored later or are never stored directly. */
export function AvailabilityRow({
  field,
  availability,
  value,
  names,
  locked,
  onEnable,
}: AvailabilityRowProps) {
  const action = availability.state === "can_be_stored" ? availability.enable_action : null;
  return (
    <div
      className="crt-value-row crt-value-unavailable"
      data-field={field.name}
      data-state="unavailable"
      data-availability={availability.state}
    >
      <span className="crt-value-label">{field.label}</span>
      <div className="crt-value-unavailable-body">
        {value !== undefined && (
          <span className="crt-value-unavailable-val crt-voice-counts">
            {shownValue(value, names, field)}
          </span>
        )}
        <p className="crt-value-reason crt-voice-reads">{availability.reason}</p>
        {action && (
          <div className="crt-value-enable">
            {action.impact && <p className="crt-value-impact crt-voice-reads">{action.impact}</p>}
            <Button
              type="button"
              variant="secondary"
              size="sm"
              disabled={locked || !onEnable}
              onClick={() => onEnable?.(action.field, action.value)}
            >
              {action.label}
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}
