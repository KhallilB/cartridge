import { type CSSProperties, useState } from "react";
import { type FieldValue, fieldValuesEqual } from "../inspector/model";
import type { EntitySchema } from "../ipc/types";
import { type PartLinks, Result } from "./Result";
import { ValueRows, type ValueRowsProps } from "./ValueRows";
import { type PreviewRecord, isOnlyChoice, labelWithoutGroup } from "./model";
import "./result.css";

export interface RecordChangeProps
  extends Pick<
    ValueRowsProps,
    "values" | "names" | "errors" | "source" | "only" | "locked" | "onRawError" | "epoch"
  > {
  readonly schema: EntitySchema;
  readonly preview: PreviewRecord;
  /** Why the change can't be shown, when previewing itself failed. */
  readonly failed: string | null;
  /** True while `preview` still answers an earlier change. */
  readonly updating?: boolean;
  readonly saved: boolean;
  readonly onChange: (field: string, value: FieldValue) => void;
}

/** The runtime starts a reason with the value's name, which its row already shows. */
function withoutLabel(reason: string, label: string): string {
  const start = `${label}: `;
  if (!reason.startsWith(start)) return reason;
  const rest = reason.slice(start.length);
  return rest.charAt(0).toUpperCase() + rest.slice(1);
}

/** The result on top, and the values that make it underneath. */
export function RecordChange(p: RecordChangeProps) {
  const { schema, preview, failed, locked, only } = p;
  const { before, after } = preview;
  const error = failed === null ? preview.error : null;
  const [pointed, setPointed] = useState<string | null>(null);
  const [opening, setOpening] = useState<{ readonly field: string } | null>(null);

  const base = before.record.fields;
  const latest = (after ?? before).record.fields;
  // A member that is removed takes its values with it.
  const values = Object.fromEntries(
    Object.entries(p.values).filter(([name]) => Object.hasOwn(latest, name)),
  );
  const editable = schema.fields.filter(
    ({ name, constraints }) =>
      !constraints.readonly && Object.hasOwn(values, name) && (only?.has(name) ?? true),
  );
  const changedFrom = (from: Readonly<Record<string, FieldValue>>) =>
    editable.filter(({ name }) => !fieldValuesEqual(from[name], values[name]));
  const changed = changedFrom(base).length > 0;

  const [suspect, ...others] = error === null ? [] : changedFrom(latest);
  const blamed = others.length === 0 ? suspect : undefined;
  const errors =
    blamed && error !== null
      ? { [blamed.name]: withoutLabel(error, blamed.label), ...p.errors }
      : p.errors;
  // A value that already shows its own error explains this one too.
  const unplaced = blamed || Object.keys(p.errors).length > 0 ? null : error;

  const now = before.outcome;
  const next = failed === null ? (after?.outcome ?? null) : null;
  const reason = failed !== null ? (now && changed ? failed : null) : unplaced;

  const links: PartLinks = {
    pointed,
    onPoint: setPointed,
    onOpen: (field) => setOpening({ field }),
    labelOf: (name) => {
      const field = editable.find((f) => f.name === name);
      const fixed = isOnlyChoice(before.limits[name], base[name], values[name]);
      return field && !fixed ? labelWithoutGroup(field) : null;
    },
  };
  const members = Math.max(now?.members.length ?? 0, next?.members.length ?? 0);

  return (
    <div
      className="crt-record-change"
      data-result={now ? true : undefined}
      style={{ "--crt-result-members": members } as CSSProperties}
    >
      {(now || reason) && (
        <div className="crt-result-block">
          {now && (
            <Result
              now={now}
              after={next}
              split={changed && (after !== null || failed !== null)}
              saved={p.saved}
              outOfDate={error !== null && next !== null}
              updating={p.updating ?? false}
              links={locked ? undefined : links}
            />
          )}
          {reason && (
            <p className="crt-result-reason" role="alert">
              {reason}
            </p>
          )}
        </div>
      )}
      <ValueRows
        schema={schema}
        base={base}
        values={values}
        limits={before.limits}
        names={p.names}
        memberTitles={
          ((changed ? next : null) ?? now)?.members.map(
            ({ title }, i) => `${i + 1}. ${title.text}`,
          ) ?? []
        }
        notes={preview.notes}
        errors={errors}
        source={p.source}
        only={only}
        locked={locked}
        pointed={pointed}
        onPoint={setPointed}
        opening={opening}
        onChange={p.onChange}
        onRawError={p.onRawError}
        epoch={p.epoch}
      />
    </div>
  );
}
