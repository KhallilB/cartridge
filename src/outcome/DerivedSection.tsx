import { Fragment } from "react";
import type { DerivedListItem, DerivedValue, RecordRef, ValueOrigin } from "../ipc/types";
import { ActionTooltip } from "../ui/ActionTooltip";

export interface DerivedSectionProps {
  readonly before: readonly DerivedValue[];
  readonly after?: readonly DerivedValue[] | null;
  readonly heading?: string;
  readonly onFocusField?: (field: string) => void;
  readonly onJump?: (target: RecordRef, label?: string) => void;
  readonly linkableSchemas?: ReadonlySet<string>;
}

const itemKey = (item: DerivedListItem): string =>
  `${item.text}\u0000${item.detail ?? ""}\u0000${item.target?.schema_id ?? ""}:${item.target?.id ?? ""}`;

function itemsEqual(a?: readonly DerivedListItem[], b?: readonly DerivedListItem[]): boolean {
  const left = a ?? [];
  const right = b ?? [];
  if (left.length !== right.length) return false;
  return left.every((item, i) => {
    const other = right[i];
    return other !== undefined && itemKey(item) === itemKey(other);
  });
}

/** Worked-out values rendered quietly apart on recessed matte stone with live Now/After diffs. */
export function DerivedSection({
  before,
  after = null,
  heading = "Worked out",
  onFocusField,
  onJump,
  linkableSchemas,
}: DerivedSectionProps) {
  const active = after ?? before;
  if (active.length === 0) return null;

  const beforeById = new Map(before.map((entry) => [entry.id, entry]));
  const canJump = (ref?: RecordRef | null): ref is RecordRef =>
    Boolean(ref && onJump) && (!linkableSchemas || linkableSchemas.has(ref?.schema_id ?? ""));

  const rows = active.map((entry) => {
    const prev = after !== null ? beforeById.get(entry.id) : undefined;
    const valueChanged = after !== null && (prev === undefined || prev.value !== entry.value);
    const listChanged =
      after !== null && (prev === undefined || !itemsEqual(prev.items, entry.items));
    return { entry, prev, valueChanged, listChanged, changed: valueChanged || listChanged };
  });

  const liveSummary = rows
    .filter((r) => r.changed)
    .map(({ entry, prev, valueChanged }) => {
      if (!prev) return `Added ${entry.label}: ${entry.value}`;
      if (valueChanged) return `Updated ${entry.label}: ${prev.value} to ${entry.value}`;
      const prevKeys = new Set((prev.items ?? []).map(itemKey));
      const added = (entry.items ?? [])
        .filter((item) => !prevKeys.has(itemKey(item)))
        .map((item) => item.text);
      return added.length > 0
        ? `Updated ${entry.label}: ${added.join(", ")}`
        : `Updated ${entry.label}`;
    })
    .join(". ");

  const renderOrigin = (origin: ValueOrigin) => {
    if (origin.kind === "field") {
      if (!onFocusField) return <span>{origin.label}</span>;
      return (
        <ActionTooltip label={`Focus ${origin.label}`}>
          <button
            type="button"
            className="crt-derived-link"
            onClick={() => onFocusField(origin.field)}
          >
            {origin.label}
          </button>
        </ActionTooltip>
      );
    }
    if (!canJump(origin.record)) return <span>{origin.label}</span>;
    return (
      <ActionTooltip label={`Open ${origin.label}`}>
        <button
          type="button"
          className="crt-derived-link"
          onClick={() => onJump?.(origin.record, origin.label)}
        >
          {origin.label}
          <span aria-hidden="true"> ↗</span>
        </button>
      </ActionTooltip>
    );
  };

  return (
    <section className="crt-derived" aria-label={heading}>
      <h5 className="crt-derived-heading crt-voice-names">{heading}</h5>
      <div className="crt-derived-list">
        {rows.map(({ entry, prev, valueChanged, listChanged, changed }) => {
          const prevItemKeys = new Set((prev?.items ?? []).map(itemKey));
          const items = entry.items ?? [];
          const origins = entry.decided_by ?? [];
          return (
            <div
              key={entry.id}
              className="crt-derived-item"
              data-derived-id={entry.id}
              data-changed={changed ? "true" : undefined}
            >
              <div className="crt-derived-header">
                <span className="crt-derived-label crt-voice-reads">{entry.label}</span>
                {valueChanged && prev ? (
                  <span className="crt-derived-diff crt-voice-counts">
                    <span className="crt-derived-now">{prev.value}</span>
                    <span className="crt-derived-arrow" aria-hidden="true">
                      {" → "}
                    </span>
                    <span className="crt-sr-only"> becomes </span>
                    <span className="crt-derived-after">{entry.value}</span>
                  </span>
                ) : (
                  <span className="crt-derived-value crt-voice-counts">{entry.value}</span>
                )}
              </div>
              {items.length > 0 && (
                <ul className="crt-derived-items">
                  {items.map((item, i) => {
                    const isNewItem = listChanged && !prevItemKeys.has(itemKey(item));
                    const target = canJump(item.target) ? item.target : null;
                    return (
                      <li
                        // biome-ignore lint/suspicious/noArrayIndexKey: derived items can repeat text entries in order.
                        key={i}
                        className="crt-derived-chip"
                        data-changed={isNewItem ? "true" : undefined}
                      >
                        {target ? (
                          <ActionTooltip label={`Open ${item.text}`}>
                            <button
                              type="button"
                              className="crt-derived-link"
                              onClick={() => onJump?.(target, item.text)}
                            >
                              <span>{item.text}</span>
                              {item.detail && (
                                <span className="crt-derived-item-detail">{item.detail}</span>
                              )}
                              <span aria-hidden="true"> ↗</span>
                            </button>
                          </ActionTooltip>
                        ) : (
                          <span>
                            {item.text}
                            {item.detail && (
                              <span className="crt-derived-item-detail">{item.detail}</span>
                            )}
                          </span>
                        )}
                      </li>
                    );
                  })}
                </ul>
              )}
              {entry.reason && <p className="crt-derived-reason crt-voice-reads">{entry.reason}</p>}
              {origins.length > 0 && (
                <p className="crt-derived-origins crt-voice-reads">
                  <span className="crt-derived-origins-prefix">Decided by </span>
                  {origins.map((origin, i) => (
                    <Fragment
                      key={
                        origin.kind === "field"
                          ? `f:${origin.field}`
                          : `r:${origin.record.schema_id}:${origin.record.id}`
                      }
                    >
                      {i > 0 && <span aria-hidden="true">, </span>}
                      {renderOrigin(origin)}
                    </Fragment>
                  ))}
                </p>
              )}
            </div>
          );
        })}
      </div>
      <div className="crt-sr-only" aria-live="polite" aria-atomic="true">
        {liveSummary}
      </div>
    </section>
  );
}
