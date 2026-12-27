import {
  type FormEvent,
  createContext,
  useContext,
  useLayoutEffect,
  useReducer,
  useRef,
} from "react";
import { type FieldValue, fieldValuesEqual } from "../inspector/model";
import type { EntitySchema, FieldAvailability, FieldDescriptor } from "../ipc/types";
import { type PreviewRecord, isStillThere, namesFor, shownValue } from "./model";
import type { Names } from "./useNames";

/** What an editor or a card shows of one record, with your changes in it. */
export interface ShownRecord {
  readonly schema: EntitySchema;
  readonly preview: PreviewRecord;
  readonly values: Readonly<Record<string, FieldValue>>;
  readonly names: Names;
  /** Why a value on screen can't be saved, or typed text can't be read. */
  readonly errors: Readonly<Record<string, string>>;
  /** Why the change can't be shown, when previewing itself failed. */
  readonly failed: string | null;
  readonly updating?: boolean;
  /** What a card with several records calls it. */
  readonly label?: string;
  readonly only?: ReadonlySet<string>;
}

/** The runtime starts a reason with the value's name, which its row already shows. */
function withoutLabel(reason: string, label: string): string {
  const start = `${label}: `;
  if (!reason.startsWith(start)) return reason;
  const rest = reason.slice(start.length);
  return rest.charAt(0).toUpperCase() + rest.slice(1);
}

const NO_AVAILABILITY: Readonly<Record<string, FieldAvailability>> = {};

/** The values that can be edited, and what is wrong with them or with the record as a whole. */
export function readShown(shown: ShownRecord) {
  const { schema, preview, failed, only, updating = false } = shown;
  const { before, after } = preview;
  const error = failed === null ? preview.error : null;
  const base = before.record.fields;
  const latest = (after ?? before).record.fields;
  // A member that is removed takes its values with it.
  const values: Record<string, FieldValue> = Object.fromEntries(
    Object.entries(shown.values).filter(([name]) => failed !== null || isStillThere(preview, name)),
  );
  if (failed === null && after !== null && error === null) {
    const orderField = schema.members?.order_field;
    const sentinel = schema.members?.new_slot_sentinel ?? 255;
    const editedOrder =
      orderField && Object.hasOwn(preview.edits, orderField)
        ? preview.edits[orderField]
        : undefined;
    const replacedSlots = new Set<number>();
    if (editedOrder?.kind === "list") {
      editedOrder.value.forEach((item, pos) => {
        if (typeof item.value === "number" && (item.value === sentinel || item.value !== pos)) {
          replacedSlots.add(pos);
        }
      });
    }
    const fieldSlot = new Map<string, number>();
    if (replacedSlots.size > 0) {
      for (const f of schema.fields) {
        if (f.display?.member != null) fieldSlot.set(f.name, f.display.member);
      }
    }
    for (const [name, value] of Object.entries(after.record.fields)) {
      const slot = fieldSlot.get(name);
      // Replacement slots reuse baseline field names; show preview defaults until edited.
      const isReplacedUnedited =
        slot !== undefined &&
        replacedSlots.has(slot) &&
        !Object.hasOwn(preview.edits, name) &&
        (!Object.hasOwn(values, name) || fieldValuesEqual(values[name], base[name]));
      if ((!Object.hasOwn(values, name) && !Object.hasOwn(base, name)) || isReplacedUnedited) {
        values[name] = value;
      }
    }
  }
  const availability =
    failed === null && after && error === null
      ? (after.availability ?? NO_AVAILABILITY)
      : before.availability;
  const editable = schema.fields.filter(({ name, constraints }) => {
    const avail = availability?.[name];
    return (
      !constraints.readonly &&
      (!avail || avail.state === "stored") &&
      Object.hasOwn(values, name) &&
      (only?.has(name) ?? true)
    );
  });
  const asked = { ...base, ...preview.edits };
  const changedSinceAfter = editable.filter(
    ({ name }) => Object.hasOwn(latest, name) && !fieldValuesEqual(asked[name], latest[name]),
  );
  const refusedField =
    editable.find(({ label }) => error?.startsWith(`${label}: `)) ??
    (changedSinceAfter.length === 1 ? changedSinceAfter[0] : undefined);
  const corrected =
    updating &&
    refusedField !== undefined &&
    !fieldValuesEqual(asked[refusedField.name], values[refusedField.name]);
  const errors =
    refusedField && error !== null && !corrected
      ? { [refusedField.name]: withoutLabel(error, refusedField.label), ...shown.errors }
      : shown.errors;
  // A value that already shows its own error explains this one too.
  const unplaced = refusedField || Object.keys(shown.errors).length > 0 ? null : error;
  return { base, values, editable, errors, unplaced };
}

/** A value you changed that can be saved, in the words of the control that shows it. */
export interface ShownChange {
  readonly field: FieldDescriptor;
  readonly value: FieldValue | undefined;
  readonly words: string;
}

/** What Save would save of it. `asked` names the values to look at, instead of all that differ. */
export function changesIn(shown: ShownRecord, asked?: readonly string[]): readonly ShownChange[] {
  const { base, values, editable, errors, unplaced } = readShown(shown);
  if (unplaced !== null) return [];
  const { before, after } = shown.preview;
  const isChanged = (name: string) =>
    asked?.includes(name) ?? !fieldValuesEqual(base[name], values[name]);
  const fields = asked ? shown.schema.fields : editable;
  return fields
    .filter(({ name }) => isChanged(name) && errors[name] === undefined)
    .filter(({ name }) => shown.failed !== null || isStillThere(shown.preview, name))
    .map((field) => {
      const value = values[field.name];
      const names = namesFor(field, shown.names, after ? [before, after] : [before]);
      return { field, value, words: shownValue(value, names) };
    });
}

/** The records that are on screen in one place, for someone who shows elsewhere what they hold. */
export interface ShownRecords {
  get(): ReadonlyMap<string, ShownRecord>;
  subscribe(listener: () => void): () => void;
  /** Null once it isn't shown any more. */
  show(key: string, record: ShownRecord | null): void;
}

export function createShownRecords(): ShownRecords {
  let all: ReadonlyMap<string, ShownRecord> = new Map();
  const listeners = new Set<() => void>();
  return {
    get: () => all,
    subscribe(listener) {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    show(key, record) {
      const next = new Map(all);
      if (record) next.set(key, record);
      else if (!next.delete(key)) return;
      all = next;
      for (const listener of listeners) listener();
    },
  };
}

/** Where the records drawn below this are told. */
export const ShownRecordsContext = createContext<ShownRecords | null>(null);

/** Whether a number box holds text that isn't its value, such as none or a lone minus. */
const isHalfTyped = (input: HTMLInputElement, value: FieldValue | undefined) =>
  typeof value?.value === "number" &&
  (input.value.trim() === "" || Number(input.value.replace(/[\s,]/g, "")) !== value.value);

/**
 * Tells what a record on screen holds, until it is gone. A number box says nothing of half-typed
 * text, and drops it once it is left, so that is looked up in the box. Returns its listeners.
 */
export function useTellShown(record: ShownRecord, onHalfTyped?: (field: string | null) => void) {
  const shown = useContext(ShownRecordsContext);
  const { schema_id, entity_id } = record.preview;
  // A review's card tells under this too. No one reads it then, and the editor tells again after.
  const key = `${schema_id}:${entity_id}`;
  const typedIn = useRef<{ readonly field: string; readonly input: HTMLInputElement } | null>(null);
  const told = useRef<string | null>(null);
  const [, lookAgain] = useReducer((count: number) => count + 1, 0);
  useLayoutEffect(() => {
    const { field = "", input } = typedIn.current ?? {};
    const isHalf = input?.isConnected && isHalfTyped(input, record.values[field]);
    const errors = isHalf ? { [field]: "Half typed", ...record.errors } : record.errors;
    shown?.show(key, { ...record, errors });
    const half = isHalf ? field : null;
    if (told.current !== half) onHalfTyped?.(half);
    told.current = half;
  });
  useLayoutEffect(() => () => shown?.show(key, null), [shown, key]);
  return {
    onChange: ({ target }: FormEvent) => {
      const field = target instanceof HTMLInputElement && target.closest("[data-field]");
      if (!(field instanceof HTMLElement) || (!shown && !onHalfTyped)) return;
      typedIn.current = { field: field.dataset.field ?? "", input: target as HTMLInputElement };
      lookAgain();
    },
    onBlur: () => {
      if (!typedIn.current) return;
      typedIn.current = null;
      lookAgain();
    },
  };
}
