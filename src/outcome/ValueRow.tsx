import { Button, Select, type SurfaceState } from "@kb.ui/react";
import { Fragment, useContext, useMemo, useRef, useState } from "react";
import { RefSourceContext, linkText } from "../inspector/RefSource";
import { FIELD_RENDERERS } from "../inspector/fieldRenderers";
import { type FieldValue, fieldValuesEqual, isNumberKind } from "../inspector/model";
import type { FieldAvailability, FieldDescriptor, RecordRef } from "../ipc/types";
import { ActionTooltip } from "../ui/ActionTooltip";
import { MAX_GRID_PICTURES, PicturePicker } from "./PicturePicker";
import {
  LONG_LIST,
  SearchableList,
  type SearchableOption,
  formatSearchableLabel,
} from "./SearchableList";
import {
  type NameEntry,
  type Named,
  type OutcomeNote,
  isNumbered,
  numberIn,
  shownValue,
} from "./model";
import { showRow } from "./showRow";
import type { Highlight } from "./useHighlight";
import type { PictureSource } from "./usePictures";

export { SearchableList } from "./SearchableList";
export type ValueSource = "you" | "agent";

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

function NamedValue({ value, names, onPick, surfaceState, ...rest }: NamedValueProps) {
  const options = useMemo<readonly SearchableOption[]>(() => {
    const listed = names.map((entry) => ({
      value: String(entry.value),
      label: entry.name,
      detail: entry.detail,
    }));
    if (names.some((entry) => entry.value === value)) return listed;
    return [{ value: String(value), label: `${value}, Unknown` }, ...listed];
  }, [names, value]);
  const shared = { ...rest, value: String(value) };
  const pick = (next: string) => onPick(Number(next));
  if (names.length > LONG_LIST)
    return <SearchableList {...shared} options={options} onPick={pick} />;
  const selectOptions = options.map((o) => ({ value: o.value, label: formatSearchableLabel(o) }));
  const baseByValue = new Map(options.map((o) => [o.value, o.label]));
  // Inside the pane, a list would scroll it on opening, and lie under its footer.
  return (
    <Select
      {...shared}
      options={selectOptions}
      renderValue={(opt) => baseByValue.get(opt.value) ?? opt.label}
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
  readonly names?: readonly Named[];
  readonly pictures?: PictureSource;
  readonly notes: readonly OutcomeNote[];
  readonly error?: string;
  readonly source: ValueSource;
  readonly locked: boolean;
  readonly highlight: Highlight;
  readonly onChange: (field: string, value: FieldValue) => void;
  readonly onRawError?: (field: string, error: string | null) => void;
  readonly onJump?: (target: RecordRef, label?: string) => void;
  readonly linkableSchemas?: ReadonlySet<string>;
}

export function ValueRow(p: ValueRowProps) {
  const { field, base, value, names, error, locked, highlight, onChange } = p;
  const row = useRef<HTMLDivElement>(null);
  const [undoEpoch, setUndoEpoch] = useState(0);
  const changed = base !== undefined && !fieldValuesEqual(base, value);
  const surfaceState = !changed ? "default" : p.source === "agent" ? "proposed" : "committed";
  const number = numberIn(value);
  const links = useContext(RefSourceContext);
  const show = (it: FieldValue | undefined) =>
    linkText(links, field, it) ?? shownValue(it, names, field);
  const old = show(base);
  const pictureSet = field.display?.picture;

  const named = names &&
    number !== null && {
      label: field.label,
      value: number,
      names: names.filter(isNumbered),
      error,
      readOnly: locked || field.constraints.readonly,
      onPick: (next: number) => onChange(field.name, { ...value, value: next } as FieldValue),
    };

  /** The pressed button goes away with the change, so the control takes its focus. */
  const replace = (next: FieldValue) => {
    onChange(field.name, next);
    p.onRawError?.(field.name, null);
    if (field.field_type.kind === "list") setUndoEpoch((n) => n + 1);
    row.current?.querySelector<HTMLElement>(CONTROL)?.focus();
  };

  const multiline = field.field_type.kind === "bitset" || field.field_type.kind === "list";
  const linkSchema =
    field.field_type.kind === "list"
      ? null
      : (field.display?.link_schema ??
        (field.field_type.kind === "entity_ref" ? field.field_type.target_schema : null));
  const jumpId =
    linkSchema && p.onJump && (!p.linkableSchemas || p.linkableSchemas.has(linkSchema))
      ? number !== null
        ? String(number)
        : value.kind === "entity_ref" && value.value.trim()
          ? value.value.trim()
          : null
      : null;
  const jumpLabel = jumpId !== null ? show(value) : null;

  return (
    <div
      ref={row}
      className="crt-value-row"
      data-field={field.name}
      data-state={surfaceState}
      data-multiline={multiline ? "true" : undefined}
      data-linked={jumpId !== null ? "true" : undefined}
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
          <Fragment key={undoEpoch}>
            {FIELD_RENDERERS[field.field_type.kind]({
              field,
              value,
              base,
              names,
              error,
              readOnly: locked,
              surfaceState,
              onChange: (next) => onChange(field.name, next),
              onRawError: p.onRawError,
              onJump: p.onJump,
              linkableSchemas: p.linkableSchemas,
            })}
          </Fragment>
        )}
      </div>
      {linkSchema && jumpId !== null && jumpLabel !== null && (
        <ActionTooltip label={`Open ${jumpLabel}`}>
          <button
            type="button"
            className="crt-jump-btn crt-value-jump"
            aria-label={`Open ${jumpLabel}`}
            onClick={() => p.onJump?.({ schema_id: linkSchema, id: jumpId }, jumpLabel)}
          >
            <span aria-hidden="true">↗</span>
          </button>
        </ActionTooltip>
      )}
      {changed && base && !field.constraints.readonly && (
        <span className="crt-value-undo" data-value={show(value)}>
          <ActionTooltip label={`Put back to ${old}`}>
            <button
              type="button"
              className="crt-value-old"
              disabled={locked}
              aria-label={`Put ${field.label.toLowerCase()} back to ${old}`}
              onClick={() => replace(base)}
            >
              <span aria-hidden="true">↺ </span>
              {/* A linked name needs all the room; the tooltip says what it was. */}
              {base.kind === "entity_ref" ? null : old}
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

export function undoStorageLabel(label: string): string {
  const lower = label.toLowerCase();
  if (lower.startsWith("enable ")) return `Undo enabling ${lower.slice(7)}`;
  if (lower.startsWith("store ")) return `Cancel ${lower.slice(6)}`;
  return `Cancel ${lower}`;
}

export function fallbackRevertValue(value: FieldValue): FieldValue | null {
  if (value.kind === "bool") return { kind: "bool", value: !value.value };
  if (isNumberKind(value.kind) && typeof value.value === "number") {
    return { kind: value.kind, value: value.value === 0 ? 1 : 0 };
  }
  if (value.kind === "text") return { kind: "text", value: value.value === "" ? " " : "" };
  return null;
}

export interface AvailabilityRowProps {
  readonly field: FieldDescriptor;
  readonly availability: Exclude<FieldAvailability, { readonly state: "stored" }>;
  readonly value?: FieldValue;
  readonly names?: readonly Named[];
  readonly error?: string;
  readonly source?: ValueSource;
  readonly locked: boolean;
  readonly actionValue?: FieldValue;
  readonly actionBase?: FieldValue;
  readonly onEnable?: (field: string, value: FieldValue) => void;
  readonly onClearField?: (field: string) => void;
}

/** Honest matte-stone row for values that can be stored later or are never stored directly. */
export function AvailabilityRow({
  field,
  availability,
  value,
  names,
  error,
  source = "you",
  locked,
  actionValue,
  actionBase,
  onEnable,
  onClearField,
}: AvailabilityRowProps) {
  const action =
    availability.state === "can_be_stored" ? (availability.enable_action ?? null) : null;
  const staged =
    action !== null &&
    fieldValuesEqual(actionValue, action.value) &&
    !fieldValuesEqual(actionBase, action.value);
  const revertValue = action !== null ? (actionBase ?? fallbackRevertValue(action.value)) : null;
  const canUndo =
    staged && (actionBase !== undefined || onClearField !== undefined || revertValue !== null);

  return (
    <div
      className="crt-value-row crt-value-unavailable"
      data-field={field.name}
      data-state="unavailable"
      data-availability={availability.state}
      data-staged={staged ? "true" : undefined}
    >
      <span className="crt-value-label">{field.label}</span>
      <div className="crt-value-unavailable-body">
        {value !== undefined && (
          <span className="crt-value-unavailable-val crt-voice-counts">
            {shownValue(value, names, field)}
          </span>
        )}
        <p className="crt-value-reason crt-voice-reads">{availability.reason}</p>
        {error && error !== availability.reason && (
          <p className="crt-bitset-error crt-voice-reads" role="alert">
            {error}
          </p>
        )}
        {action && onEnable && (
          <div className="crt-value-enable">
            {staged ? (
              <>
                <span className="crt-value-pending crt-voice-names" data-source={source}>
                  Pending
                </span>
                {canUndo && (
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    disabled={locked}
                    aria-label={undoStorageLabel(action.label)}
                    onClick={() => {
                      if (actionBase !== undefined) onEnable(action.field, actionBase);
                      else if (onClearField) onClearField(action.field);
                      else if (revertValue !== null) onEnable(action.field, revertValue);
                    }}
                  >
                    Undo
                  </Button>
                )}
              </>
            ) : (
              <Button
                type="button"
                variant="secondary"
                size="sm"
                disabled={locked}
                onClick={() => onEnable(action.field, action.value)}
              >
                {action.label}
              </Button>
            )}
            {action.impact && <p className="crt-value-impact crt-voice-reads">{action.impact}</p>}
          </div>
        )}
      </div>
    </div>
  );
}
