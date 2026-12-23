import { Combobox, Select, type SurfaceState } from "@kb.ui/react";
import { type KeyboardEvent, type SyntheticEvent, useMemo, useRef, useState } from "react";
import { FIELD_RENDERERS } from "../inspector/fieldRenderers";
import { type FieldValue, fieldValuesEqual } from "../inspector/model";
import type { FieldDescriptor } from "../ipc/types";
import { type NameEntry, type OutcomeNote, numberIn, shownValue } from "./model";

export type ValueSource = "you" | "agent";

/** Longer name lists can be searched. */
const LONG_LIST = 15;
const CONTROL = ".kb-select-control, input:not([aria-hidden])";

interface NamedValueProps {
  readonly label: string;
  readonly value: number;
  readonly names: readonly NameEntry[];
  readonly error?: string;
  readonly readOnly: boolean;
  readonly surfaceState: SurfaceState;
  readonly onPick: (value: number) => void;
}

/** Selects the current name, so typing starts a new search. A half-typed search is left alone. */
const selectName = (event: SyntheticEvent, name: string) => {
  const input = event.target;
  if (!(input instanceof HTMLInputElement) || input.value !== name) return;
  if (input.selectionStart === input.selectionEnd) input.select();
};

/** Escape on a closed Combobox blanks it and goes no further, so send it past to the panel. */
const passEscape = (event: KeyboardEvent<HTMLDivElement>) => {
  const { target, currentTarget, key } = event;
  if (key !== "Escape" || !(target instanceof HTMLInputElement)) return;
  if (target.getAttribute("aria-expanded") === "true") return;
  event.stopPropagation();
  currentTarget.dispatchEvent(
    new window.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }),
  );
};

function NamedValue(p: NamedValueProps) {
  const { value, names, onPick, surfaceState } = p;
  const [search, setSearch] = useState<{ readonly from: number; readonly text: string } | null>(
    null,
  );
  const options = useMemo(() => {
    const listed = names.map((entry) => ({ value: String(entry.value), label: entry.name }));
    if (names.some((entry) => entry.value === value)) return listed;
    return [{ value: String(value), label: `${value}, Unknown` }, ...listed];
  }, [names, value]);
  const shared = {
    label: p.label,
    options,
    value: String(value),
    error: p.error,
    readOnly: p.readOnly,
    // Clearing the search box is not a choice.
    onValueChange: (next: string | null) => next !== null && onPick(Number(next)),
  };
  if (names.length <= LONG_LIST) return <Select {...shared} surfaceState={surfaceState} />;
  const name = options.find((option) => option.value === shared.value)?.label ?? "";
  return (
    <Combobox
      {...shared}
      size="sm"
      // Leaving, or a new value, drops the search. Otherwise a cleared box would look like no value.
      inputValue={search?.from === value ? search.text : name}
      onInputValueChange={(text) => setSearch({ from: value, text })}
      onKeyDownCapture={passEscape}
      onBlur={() => setSearch(null)}
      onFocus={(event) => selectName(event, name)}
      onClick={(event) => selectName(event, name)}
    />
  );
}

export interface ValueRowProps {
  /** Labelled and limited as this record shows it. */
  readonly field: FieldDescriptor;
  readonly base: FieldValue | undefined;
  readonly value: FieldValue;
  readonly names?: readonly NameEntry[];
  readonly notes: readonly OutcomeNote[];
  readonly error?: string;
  readonly source: ValueSource;
  readonly locked: boolean;
  readonly pointed: boolean;
  readonly onPoint: (field: string | null) => void;
  readonly onChange: (field: string, value: FieldValue) => void;
  readonly onRawError?: (field: string, error: string | null) => void;
}

export function ValueRow(p: ValueRowProps) {
  const { field, base, value, names, error, locked, onPoint, onChange } = p;
  const row = useRef<HTMLDivElement>(null);
  const changed = base !== undefined && !fieldValuesEqual(base, value);
  const surfaceState = !changed ? "default" : p.source === "agent" ? "proposed" : "committed";
  const number = numberIn(value);
  const old = shownValue(base, names);

  /** The pressed button goes away with the change, so the control takes its focus. */
  const replace = (next: FieldValue) => {
    onChange(field.name, next);
    row.current?.querySelector<HTMLElement>(CONTROL)?.focus();
  };

  return (
    <div
      ref={row}
      className="crt-value-row"
      data-field={field.name}
      data-state={surfaceState}
      data-invalid={error ? true : undefined}
      data-locked={locked || undefined}
      data-pointed={p.pointed || undefined}
      onPointerEnter={() => onPoint(field.name)}
      onPointerLeave={() => onPoint(null)}
      onFocus={() => onPoint(field.name)}
      onBlur={() => onPoint(null)}
    >
      <span className="crt-value-label" aria-hidden="true">
        {field.label}
      </span>
      <div className="crt-value-control">
        {names && number !== null ? (
          <NamedValue
            label={field.label}
            value={number}
            names={names}
            error={error}
            readOnly={locked || field.constraints.readonly}
            surfaceState={surfaceState}
            onPick={(next) => onChange(field.name, { ...value, value: next } as FieldValue)}
          />
        ) : (
          FIELD_RENDERERS[field.field_type.kind]({
            field,
            value,
            error,
            readOnly: locked,
            surfaceState,
            onChange: (next) => onChange(field.name, next),
            onRawError: p.onRawError,
          })
        )}
      </div>
      {changed && base && (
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
