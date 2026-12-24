import { Disclosure } from "@kb.ui/react";
import { useEffect, useId, useRef, useState } from "react";
import { type FieldValue, type RecordDetail, formatBytes, withLimit } from "../inspector/model";
import type { EntitySchema, FieldDescriptor } from "../ipc/types";
import { Glide } from "../ui/Glide";
import { SavedRow, ValueRow, type ValueSource, openControl } from "./ValueRow";
import {
  type FieldLimit,
  type NameEntry,
  type OutcomeNote,
  isOnlyChoice,
  memberName,
  namesFor,
  numberIn,
  shownValue,
} from "./model";
import type { Highlight } from "./useHighlight";
import type { PictureSource } from "./usePictures";
import "./outcome.css";

export type { ValueSource } from "./ValueRow";

export interface ValueRowsProps {
  readonly schema: EntitySchema;
  readonly base: Readonly<Record<string, FieldValue>>;
  readonly values: Readonly<Record<string, FieldValue>>;
  readonly limits: Readonly<Record<string, FieldLimit>>;
  readonly names: ReadonlyMap<string, readonly NameEntry[]>;
  /** The record before and after, whose own names for what they hold come first. */
  readonly named?: readonly RecordDetail[];
  /** Where pictures are read from. Without it, a pictured value is chosen from a list. */
  readonly pictures?: PictureSource;
  readonly memberTitles: readonly string[];
  readonly notes: readonly OutcomeNote[];
  readonly errors: Readonly<Record<string, string>>;
  readonly source: ValueSource;
  /** Lists just these values, without technical details. */
  readonly only?: ReadonlySet<string>;
  readonly locked: boolean;
  /** Shows what was saved as plain labels, with nothing to change. */
  readonly saved?: boolean;
  readonly highlight: Highlight;
  /** Opens this value's control. Each new object opens it again. */
  readonly opening?: { readonly field: string } | null;
  readonly onChange: (field: string, value: FieldValue) => void;
  /** Reports text that isn't a value yet, such as half an address. */
  readonly onRawError?: (field: string, error: string | null) => void;
  /** Changing this drops such text. */
  readonly epoch?: number;
}

interface Group {
  readonly key: string;
  readonly title: string | null;
  readonly fixed: string[];
  readonly fields: FieldDescriptor[];
}

/** Enough to recognise a long run of bytes; the Bytes panel shows the rest. */
const SHOWN_BYTES = 16;

/** The short label needs its group's heading above it to make sense. */
const rowLabel = ({ label, display }: FieldDescriptor) =>
  (display?.group ? display.short_label : null) ?? label;

/** The number itself, with its name when no control above shows it. */
function rawValue(value: FieldValue | undefined, names?: readonly NameEntry[]): string {
  const named = names?.find((entry) => entry.value === numberIn(value));
  if (named) return `${named.value}, ${named.name}`;
  if (value?.kind !== "bytes" || value.value.length <= SHOWN_BYTES) return shownValue(value, names);
  const start = formatBytes(value.value.slice(0, SHOWN_BYTES));
  return `${start} … (${value.value.length.toLocaleString("en-US")} bytes)`;
}

/** Splits fields into groups, both in the order the profile lists them. */
function groupFields(p: ValueRowsProps, present: readonly FieldDescriptor[]): readonly Group[] {
  const groups = new Map<string, Group>();
  const members = new Set(present.flatMap((f) => f.display?.member ?? []));
  for (const field of present) {
    const { technical = false, group = null, member: slot = null } = field.display ?? {};
    if (p.only ? !p.only.has(field.name) : technical || field.constraints.readonly) continue;
    const member = members.size > 1 ? slot : null;
    const key = JSON.stringify([group, member]);
    const title = member === null ? group : (p.memberTitles[member] ?? memberName(group, member));
    const found = groups.get(key) ?? { key, title, fixed: [], fields: [] };
    groups.set(key, found);

    const limit = p.limits[field.name];
    const value = p.values[field.name]?.value;
    if (isOnlyChoice(limit, p.base[field.name], p.values[field.name]))
      found.fixed.push(limit?.reason ?? `${rowLabel(field)} ${value}`);
    else found.fields.push(field);
  }
  return [...groups.values()];
}

/** A record's values: named controls in the profile's groups, raw numbers under a closed heading. */
export function ValueRows(p: ValueRowsProps) {
  const id = useId();
  const root = useRef<HTMLDivElement>(null);
  const [opened, setOpened] = useState<boolean | null>(null);
  const [skipAnimation, setSkipAnimation] = useState(false);
  const { opening = null } = p;
  const [lastOpening, setLastOpening] = useState(opening);
  const present = p.schema.fields.filter((f) => Object.hasOwn(p.values, f.name));
  const groups = groupFields(p, present);
  const namesOf = (field: FieldDescriptor) => namesFor(field, p.names, p.named ?? []);

  const row = (field: FieldDescriptor) => {
    const value = p.values[field.name];
    if (!value) return null;
    const shared = {
      field: { ...withLimit(field, p.limits[field.name]), label: rowLabel(field) },
      base: p.base[field.name],
      value,
      names: namesOf(field),
    };
    if (p.saved) return <SavedRow key={field.name} {...shared} />;
    const keepsText = value.kind === "pointer" || value.kind === "bytes";
    return (
      <ValueRow
        key={keepsText ? `${field.name}:${p.epoch ?? 0}` : field.name}
        {...shared}
        pictures={p.pictures}
        notes={p.notes.filter((note) => note.field === field.name)}
        error={p.errors[field.name]}
        source={p.source}
        locked={p.locked}
        highlight={p.highlight}
        onChange={p.onChange}
        onRawError={p.onRawError}
      />
    );
  };

  const details = p.only ? [] : present;
  const editable = details.filter((f) => f.display?.technical && !f.constraints.readonly);
  const raw = details.filter((f) => f.constraints.readonly || namesOf(f));
  if (opening !== lastOpening) {
    setLastOpening(opening);
    if (editable.some((f) => f.name === opening?.field)) {
      setOpened(true);
      setSkipAnimation(true);
    }
  }
  useEffect(() => {
    if (!opening) return;
    // By the next frame Technical details has its full height, so its row can be scrolled to.
    const frame = requestAnimationFrame(() => {
      const rows = root.current?.querySelectorAll<HTMLElement>("[data-field]") ?? [];
      const row = [...rows].find(({ dataset }) => dataset.field === opening.field);
      if (row) openControl(row);
      setSkipAnimation(false);
    });
    return () => cancelAnimationFrame(frame);
  }, [opening]);
  // An error must stay in sight, and a record with nothing else to show starts open.
  const open = editable.some((f) => p.errors[f.name]) || (opened ?? groups.length === 0);

  return (
    <div ref={root} className="crt-values">
      <Glide to="[data-glide]" />
      {groups.map(({ key, title, fixed, fields }, i) => (
        <div
          key={key}
          role={title ? "group" : undefined}
          aria-labelledby={title ? `${id}-${i}` : undefined}
        >
          {(title || fixed.length > 0) && (
            <div id={`${id}-${i}`} className="crt-value-heading">
              {title && <h4>{title}</h4>} {fixed.length > 0 && <span>{fixed.join(", ")}</span>}
            </div>
          )}
          {fields.map(row)}
        </div>
      ))}
      {raw.length + editable.length > 0 && (
        <Disclosure className="crt-value-details" open={open} onOpenChange={setOpened}>
          <Disclosure.Trigger>Technical details</Disclosure.Trigger>
          <Disclosure.Panel style={skipAnimation ? { transition: "none" } : undefined}>
            {raw.length > 0 && (
              <dl className="crt-voice-counts">
                {raw.map((field) => (
                  <div key={field.name}>
                    <dt>{field.label}</dt>
                    <dd>
                      {rawValue(
                        p.values[field.name],
                        field.constraints.readonly ? namesOf(field) : undefined,
                      )}
                    </dd>
                  </div>
                ))}
              </dl>
            )}
            {editable.map(row)}
          </Disclosure.Panel>
        </Disclosure>
      )}
    </div>
  );
}
