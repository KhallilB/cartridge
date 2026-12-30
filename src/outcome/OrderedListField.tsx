import { Button, Input, NumberField, Select, Switch } from "@kb.ui/react";
import { type KeyboardEvent, useContext, useEffect, useMemo, useRef, useState } from "react";
import { formatFieldValue } from "../approvals/model";
import { EntityRefPicker } from "../inspector/EntityRefPicker";
import { RefSourceContext, linkText } from "../inspector/RefSource";
import { FIELD_RENDERERS } from "../inspector/fieldRenderers";
import {
  type FieldValue,
  NUMBER_RANGE,
  fieldValuesEqual,
  isNumberKind,
  validateFieldValue,
} from "../inspector/model";
import type { FieldDescriptor, ListFieldSpec, RecordRef } from "../ipc/types";
import { ActionTooltip } from "../ui/ActionTooltip";
import { SearchableList, type SearchableOption } from "./SearchableList";
import { type NameEntry, type Named, isNumbered, numberIn, shownValue } from "./model";

export interface OrderedListFieldProps {
  readonly field: FieldDescriptor;
  readonly value: FieldValue;
  readonly base?: FieldValue;
  readonly names?: readonly Named[];
  readonly error?: string;
  readonly readOnly: boolean;
  readonly onChange: (next: FieldValue) => void;
  readonly onRawError?: (name: string, err: string | null) => void;
  readonly onJump?: (target: RecordRef, label?: string) => void;
  readonly linkableSchemas?: ReadonlySet<string>;
}

const ROW_CONTROL =
  '.kb-combobox-input, .kb-select-control, input:not([aria-hidden]), [role="switch"]';

function moveItem<T>(items: readonly T[], from: number, to: number): T[] {
  if (from === to || from < 0 || to < 0 || from >= items.length || to >= items.length) {
    return [...items];
  }
  const next = [...items];
  const [moved] = next.splice(from, 1);
  if (moved !== undefined) next.splice(to, 0, moved);
  return next;
}

/** A first value for an added item, or for a value that isn't set yet. */
export function defaultNewItem(
  spec: Omit<ListFieldSpec, "min_len" | "max_len">,
  existing: readonly FieldValue[],
  names?: readonly NameEntry[],
): FieldValue {
  const { item_type: it, item_constraints: c, empty_value: empty = null, unique = false } = spec;
  const taken = (candidate: FieldValue) =>
    (empty !== null && fieldValuesEqual(candidate, empty)) ||
    (unique && existing.some((item) => fieldValuesEqual(item, candidate)));

  if (isNumberKind(it.kind)) {
    const range = NUMBER_RANGE[it.kind];
    const min = Math.max(range.min, c.min ?? range.min);
    const max = Math.min(range.max, c.max ?? range.max);
    if (names && names.length > 0) {
      for (const entry of names) {
        if (entry.value < min || entry.value > max) continue;
        const candidate: FieldValue = { kind: it.kind, value: entry.value };
        if (!taken(candidate)) return candidate;
      }
      const firstValid = names.find((e) => e.value >= min && e.value <= max);
      if (firstValid) return { kind: it.kind, value: firstValid.value };
    }
    for (let n = min; n <= Math.min(max, min + existing.length + 2); n++) {
      const candidate: FieldValue = { kind: it.kind, value: n };
      if (!taken(candidate)) return candidate;
    }
    return { kind: it.kind, value: min };
  }
  if (it.kind === "enum") {
    const pick =
      it.variants.find((v) => !taken({ kind: "enum", value: v })) ?? it.variants[0] ?? "";
    return { kind: "enum", value: pick };
  }
  if (it.kind === "bool") return { kind: "bool", value: false };
  if (it.kind === "text") return { kind: "text", value: "" };
  if (it.kind === "entity_ref") return { kind: "entity_ref", value: "" };
  if (it.kind === "pointer") return { kind: "pointer", value: 0 };
  if (it.kind === "bitset") return { kind: "bitset", value: 0 };
  if (it.kind === "scaled_int")
    return { kind: "scaled_int", value: { display: Math.max(0, c.min ?? 0) } };
  if (it.kind === "bytes") return { kind: "bytes", value: Array<number>(it.len).fill(0) };
  return { kind: "u8", value: 0 };
}

/** Numbered ordered-list editor with add, remove, keyboard/drag reorder, and searchable choices. */
export function OrderedListField(p: OrderedListFieldProps) {
  const { field, value, base, error, readOnly, onChange, onRawError, onJump, linkableSchemas } = p;
  const names = useMemo(() => p.names?.filter(isNumbered), [p.names]);
  const links = useContext(RefSourceContext);
  const show = (item: FieldValue | undefined) =>
    linkText(links, field, item) ?? shownValue(item, names);
  const listRef = useRef<HTMLOListElement>(null);
  const addBtnRef = useRef<HTMLButtonElement>(null);
  const nextRowKeyRef = useRef(0);
  const rowMetaRef = useRef<{ readonly key: number; readonly base?: FieldValue }[]>([]);
  const prevBaseRef = useRef<FieldValue | undefined>(base);
  const itemErrsRef = useRef<Record<string, string>>({});
  const onRawErrorRef = useRef(onRawError);
  useEffect(() => {
    onRawErrorRef.current = onRawError;
  }, [onRawError]);
  useEffect(() => () => onRawErrorRef.current?.(field.name, null), [field.name]);
  const handleItemRawError = (itemName: string, err: string | null) => {
    if (err === null) delete itemErrsRef.current[itemName];
    else itemErrsRef.current[itemName] = err;
    const first = Object.values(itemErrsRef.current)[0] ?? null;
    onRawErrorRef.current?.(field.name, first);
  };
  const [dragFrom, setDragFrom] = useState<number | null>(null);
  const [dragOver, setDragOver] = useState<number | null>(null);
  const [announcement, setAnnouncement] = useState("");
  const pointerDragRef = useRef<number | null>(null);

  const spec = field.field_type.kind === "list" ? field.field_type : null;
  const items = value.kind === "list" ? value.value : null;

  const baseOptions = useMemo<readonly SearchableOption[]>(
    () =>
      names
        ? names.map((entry) => ({
            value: String(entry.value),
            label: entry.name,
            detail: entry.detail,
          }))
        : [],
    [names],
  );

  if (!spec || !items) {
    return <span className="crt-list-summary crt-voice-reads">{formatFieldValue(value)}</span>;
  }

  const baseItems = base?.kind === "list" ? base.value : undefined;
  const initialItemBase = (item: FieldValue | undefined, idx: number): FieldValue | undefined => {
    const positional = baseItems?.[idx];
    if (!item || spec.item_type.kind !== "scaled_int" || !baseItems) return positional;
    if (positional && fieldValuesEqual(item, positional)) return positional;
    // Restored scaled-int rows keep their own raw value when order no longer matches base.
    return item;
  };
  const sameBase =
    (prevBaseRef.current === undefined && base === undefined) ||
    fieldValuesEqual(prevBaseRef.current, base);
  if (!sameBase) {
    prevBaseRef.current = base;
    rowMetaRef.current = items.map((item, i) => ({
      key: nextRowKeyRef.current++,
      base: initialItemBase(item, i),
    }));
  } else {
    while (rowMetaRef.current.length < items.length) {
      const idx = rowMetaRef.current.length;
      rowMetaRef.current.push({
        key: nextRowKeyRef.current++,
        base: initialItemBase(items[idx], idx),
      });
    }
    if (rowMetaRef.current.length > items.length) {
      rowMetaRef.current.length = items.length;
    }
  }
  const rowMeta = rowMetaRef.current;

  const isReadOnly = readOnly || field.constraints.readonly;
  const itemReadOnly = isReadOnly || spec.item_constraints.readonly;
  const empty = spec.empty_value ?? null;
  const isEmpty = (item: FieldValue) => empty !== null && fieldValuesEqual(item, empty);
  const nonEmptyCount = items.filter((item) => !isEmpty(item)).length;
  const linkSchema =
    field.display?.link_schema ??
    (spec.item_type.kind === "entity_ref" ? spec.item_type.target_schema : null);
  const canLink =
    Boolean(linkSchema && onJump) && (!linkableSchemas || linkableSchemas.has(linkSchema ?? ""));

  const emit = (nextItems: readonly FieldValue[]) => {
    onChange({ kind: "list", value: nextItems });
  };

  const focusRow = (index: number) => {
    requestAnimationFrame(() => {
      const row = listRef.current?.children.item(index);
      if (row instanceof HTMLElement) {
        row.querySelector<HTMLElement>(ROW_CONTROL)?.focus();
      }
    });
  };

  const reorder = (from: number, to: number, keepFocus = false) => {
    if (
      isReadOnly ||
      from === to ||
      from < 0 ||
      to < 0 ||
      from >= items.length ||
      to >= items.length
    ) {
      return;
    }
    const movedLabel = show(items[from]);
    rowMetaRef.current = [...moveItem(rowMetaRef.current, from, to)];
    const next = moveItem(items, from, to);
    emit(next);
    setAnnouncement(`Moved ${movedLabel} to position ${to + 1} of ${next.length}.`);
    if (keepFocus) focusRow(to);
  };

  const replaceAt = (index: number, nextItem: FieldValue) => {
    if (itemReadOnly) return;
    const next = [...items];
    next[index] = nextItem;
    emit(next);
  };

  const removeAt = (index: number) => {
    if (isReadOnly) return;
    const target = items[index];
    if (!target) return;
    if (!isEmpty(target) && nonEmptyCount <= spec.min_len) return;
    const removedLabel = show(target);
    rowMetaRef.current = rowMetaRef.current.filter((_, i) => i !== index);
    const next = items.filter((_, i) => i !== index);
    emit(next);
    setAnnouncement(
      `Removed ${removedLabel} from position ${index + 1}. ${next.length} ${next.length === 1 ? "item" : "items"} remaining.`,
    );
    if (next.length > 0) focusRow(Math.min(index, next.length - 1));
    else requestAnimationFrame(() => addBtnRef.current?.focus());
  };

  const addItem = () => {
    if (isReadOnly || items.length >= spec.max_len) return;
    const created = defaultNewItem(spec, items, names);
    rowMetaRef.current = [...rowMetaRef.current, { key: nextRowKeyRef.current++, base: undefined }];
    const next = [...items, created];
    emit(next);
    const addedLabel = show(created);
    setAnnouncement(`Added ${addedLabel} at position ${next.length}.`);
    focusRow(next.length - 1);
  };

  const onRowKeyDownCapture = (index: number, e: KeyboardEvent<HTMLLIElement>) => {
    if (isReadOnly || !e.altKey) return;
    if (e.target instanceof HTMLElement && e.target.getAttribute("aria-expanded") === "true")
      return;
    if (e.key === "ArrowUp" && index > 0) {
      e.preventDefault();
      e.stopPropagation();
      reorder(index, index - 1, true);
    } else if (e.key === "ArrowDown" && index < items.length - 1) {
      e.preventDefault();
      e.stopPropagation();
      reorder(index, index + 1, true);
    }
  };

  const indexFromClientY = (clientY: number): number | null => {
    const list = listRef.current;
    if (!list || list.children.length === 0) return null;
    const children = [...list.children];
    const firstRect = children[0]?.getBoundingClientRect();
    if (firstRect && clientY < firstRect.top) return 0;
    for (let i = 0; i < children.length; i++) {
      const rect = children[i]?.getBoundingClientRect();
      if (rect && clientY >= rect.top && clientY <= rect.bottom) return i;
    }
    return children.length - 1;
  };

  const inlineError =
    error ??
    (base && fieldValuesEqual(base, value) ? null : validateFieldValue(field, value, base));

  const renderItemControl = (item: FieldValue, index: number) => {
    const itemType = spec.item_type;
    const itemLabel = `${field.label} ${index + 1}`;
    const num = numberIn(item);
    if (isNumberKind(itemType.kind) && names && num !== null) {
      const numKind = itemType.kind;
      const usedElsewhere = spec.unique
        ? new Set(
            items.flatMap((other, j) => {
              if (j === index || isEmpty(other)) return [];
              const otherNum = numberIn(other);
              return otherNum === null ? [] : [String(otherNum)];
            }),
          )
        : null;
      const rawOptions = names.some((entry) => entry.value === num)
        ? baseOptions
        : [{ value: String(num), label: `${num}, Unknown` }, ...baseOptions];
      const options = usedElsewhere
        ? rawOptions.map((o) => (usedElsewhere.has(o.value) ? { ...o, disabled: true } : o))
        : rawOptions;
      return (
        <SearchableList
          label={itemLabel}
          options={options}
          value={String(num)}
          readOnly={itemReadOnly}
          onPick={(nextStr) => replaceAt(index, { kind: numKind, value: Number(nextStr) })}
        />
      );
    }
    if (isNumberKind(itemType.kind)) {
      const numKind = itemType.kind;
      const range = NUMBER_RANGE[numKind];
      const min = Math.max(range.min, spec.item_constraints.min ?? range.min);
      const max = Math.min(range.max, spec.item_constraints.max ?? range.max);
      return (
        <NumberField
          label={itemLabel}
          size="sm"
          classNames={{ input: "crt-voice-counts" }}
          value={num}
          min={min}
          max={max}
          readOnly={itemReadOnly}
          onValueChange={(n) => n !== null && replaceAt(index, { kind: numKind, value: n })}
        />
      );
    }
    if (itemType.kind === "enum") {
      const usedElsewhere = spec.unique
        ? new Set(
            items.flatMap((other, j) =>
              j !== index && !isEmpty(other) && other.kind === "enum" ? [other.value] : [],
            ),
          )
        : null;
      return (
        <Select
          label={itemLabel}
          value={item.kind === "enum" ? item.value : null}
          options={itemType.variants.map((v) => ({
            value: v,
            label: v,
            ...(usedElsewhere?.has(v) ? { disabled: true } : {}),
          }))}
          readOnly={itemReadOnly}
          disabled={itemReadOnly}
          container={document.body}
          onValueChange={(v) => v !== null && replaceAt(index, { kind: "enum", value: v })}
        />
      );
    }
    if (itemType.kind === "text") {
      return (
        <Input
          label={itemLabel}
          size="sm"
          value={item.kind === "text" ? item.value : ""}
          readOnly={itemReadOnly}
          onChange={(e) => replaceAt(index, { kind: "text", value: e.currentTarget.value })}
        />
      );
    }
    if (itemType.kind === "bool") {
      return (
        <Switch
          label={itemLabel}
          size="sm"
          checked={item.kind === "bool" && item.value}
          readOnly={itemReadOnly}
          disabled={itemReadOnly}
          onCheckedChange={(v) => replaceAt(index, { kind: "bool", value: v })}
        />
      );
    }
    if (itemType.kind === "entity_ref" && links) {
      const { item_constraints: constraints } = spec;
      return (
        <EntityRefPicker
          field={{ name: field.name, label: itemLabel, field_type: itemType, constraints }}
          value={item}
          readOnly={itemReadOnly}
          onChange={(next) => replaceAt(index, next)}
        />
      );
    }
    if (itemType.kind === "entity_ref") {
      // Without a way to look one up, only an id typed here can be shown as one.
      const isLinked =
        item.kind === "entity_ref" && baseItems?.some((it) => it.value === item.value);
      if (isLinked) return <Input label={itemLabel} size="sm" value={show(item)} readOnly />;
      return (
        <Input
          label={itemLabel}
          size="sm"
          value={item.kind === "entity_ref" ? item.value : ""}
          readOnly={itemReadOnly}
          onChange={(e) => replaceAt(index, { kind: "entity_ref", value: e.currentTarget.value })}
        />
      );
    }
    if (
      itemType.kind === "scaled_int" ||
      itemType.kind === "bitset" ||
      itemType.kind === "pointer" ||
      itemType.kind === "bytes"
    ) {
      const meta = rowMeta[index];
      const rowKey = meta?.key ?? index;
      const itemField: FieldDescriptor = {
        name: `${field.name}_${rowKey}`,
        label: itemLabel,
        field_type: itemType,
        constraints: {
          min: spec.item_constraints?.min ?? null,
          max: spec.item_constraints?.max ?? null,
          readonly: itemReadOnly,
        },
      };
      const Renderer = FIELD_RENDERERS[itemType.kind];
      return (
        <Renderer
          field={itemField}
          value={item}
          base={meta?.base}
          readOnly={itemReadOnly}
          onChange={(nextVal) => replaceAt(index, nextVal)}
          onRawError={handleItemRawError}
        />
      );
    }
    return <span className="crt-voice-counts">{formatFieldValue(item)}</span>;
  };

  return (
    <div className="crt-ordered-list" data-readonly={isReadOnly || undefined}>
      <ol ref={listRef} className="crt-ordered-list-items" aria-label={field.label}>
        {items.map((item, index) => {
          const itemNum = numberIn(item);
          const itemEmpty = isEmpty(item);
          const itemLabel = show(item);
          const jumpId =
            !itemEmpty && itemNum !== null
              ? String(itemNum)
              : !itemEmpty && item.kind === "entity_ref" && item.value.trim()
                ? item.value.trim()
                : null;
          const cannotRemove = isReadOnly || (!itemEmpty && nonEmptyCount <= spec.min_len);
          const dropSide =
            dragOver === index && dragFrom !== null && dragFrom !== index
              ? dragFrom < index
                ? "after"
                : "before"
              : undefined;

          return (
            <li
              key={rowMeta[index]?.key ?? index}
              className="crt-ordered-item"
              data-dragging={dragFrom === index || undefined}
              data-drop-target={dropSide}
              onKeyDownCapture={(e) => onRowKeyDownCapture(index, e)}
            >
              <span className="crt-ordered-place crt-voice-counts">{index + 1}.</span>
              {!isReadOnly && items.length > 1 && (
                <ActionTooltip label="Drag to reorder">
                  <button
                    type="button"
                    className="crt-ordered-handle"
                    aria-label={`Drag item ${index + 1} to reorder`}
                    onPointerDown={(e) => {
                      if (e.button !== 0) return;
                      pointerDragRef.current = index;
                      setDragFrom(index);
                      setDragOver(index);
                      e.currentTarget.setPointerCapture?.(e.pointerId);
                    }}
                    onPointerMove={(e) => {
                      if (pointerDragRef.current === null) return;
                      const over = indexFromClientY(e.clientY);
                      if (over !== null) setDragOver(over);
                    }}
                    onPointerUp={(e) => {
                      const from = pointerDragRef.current;
                      if (from === null) return;
                      pointerDragRef.current = null;
                      if (e.currentTarget.hasPointerCapture?.(e.pointerId)) {
                        e.currentTarget.releasePointerCapture(e.pointerId);
                      }
                      const to = indexFromClientY(e.clientY) ?? dragOver;
                      if (to !== null && from !== to) reorder(from, to);
                      setDragFrom(null);
                      setDragOver(null);
                    }}
                    onPointerCancel={() => {
                      pointerDragRef.current = null;
                      setDragFrom(null);
                      setDragOver(null);
                    }}
                  >
                    <span aria-hidden="true">⋮⋮</span>
                  </button>
                </ActionTooltip>
              )}
              <div className="crt-ordered-control">{renderItemControl(item, index)}</div>
              <div className="crt-ordered-actions">
                {canLink && linkSchema && jumpId !== null && (
                  <ActionTooltip label={`Open ${itemLabel}`}>
                    <button
                      type="button"
                      className="crt-ordered-btn crt-jump-btn"
                      aria-label={`Open ${itemLabel}`}
                      onClick={() => onJump?.({ schema_id: linkSchema, id: jumpId }, itemLabel)}
                    >
                      <span aria-hidden="true">↗</span>
                    </button>
                  </ActionTooltip>
                )}
                <ActionTooltip label="Move up" shortcut="Alt+↑">
                  <button
                    type="button"
                    className="crt-ordered-btn"
                    aria-label={`Move item ${index + 1} up`}
                    disabled={isReadOnly || index === 0}
                    onClick={() => reorder(index, index - 1)}
                  >
                    <span aria-hidden="true">↑</span>
                  </button>
                </ActionTooltip>
                <ActionTooltip label="Move down" shortcut="Alt+↓">
                  <button
                    type="button"
                    className="crt-ordered-btn"
                    aria-label={`Move item ${index + 1} down`}
                    disabled={isReadOnly || index === items.length - 1}
                    onClick={() => reorder(index, index + 1)}
                  >
                    <span aria-hidden="true">↓</span>
                  </button>
                </ActionTooltip>
                <ActionTooltip
                  label={
                    cannotRemove && !isReadOnly
                      ? `Needs at least ${spec.min_len} ${spec.min_len === 1 ? "item" : "items"}`
                      : "Remove item"
                  }
                >
                  <button
                    type="button"
                    className="crt-ordered-btn crt-ordered-remove"
                    aria-label={`Remove item ${index + 1}`}
                    disabled={cannotRemove}
                    onClick={() => removeAt(index)}
                  >
                    <span aria-hidden="true">×</span>
                  </button>
                </ActionTooltip>
              </div>
            </li>
          );
        })}
      </ol>
      <div className="crt-ordered-foot">
        <ActionTooltip
          label={
            items.length >= spec.max_len
              ? `At maximum of ${spec.max_len} ${spec.max_len === 1 ? "item" : "items"}`
              : `Add item to ${field.label.toLowerCase()}`
          }
        >
          <Button
            ref={addBtnRef}
            type="button"
            variant="secondary"
            size="sm"
            disabled={isReadOnly || items.length >= spec.max_len}
            onClick={addItem}
          >
            Add
          </Button>
        </ActionTooltip>
        <span className="crt-ordered-count crt-voice-counts">
          {items.length} / {spec.max_len}
        </span>
      </div>
      {inlineError && (
        <p className="crt-bitset-error crt-voice-reads" role="alert">
          {inlineError}
        </p>
      )}
      <div className="crt-sr-only" aria-live="polite" aria-atomic="true">
        {announcement}
      </div>
    </div>
  );
}
