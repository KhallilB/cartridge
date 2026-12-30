import { Button, Disclosure } from "@kb.ui/react";
import { useEffect, useId, useRef, useState } from "react";
import {
  type FieldValue,
  type RecordDetail,
  fieldValuesEqual,
  formatBytes,
  isNumberKind,
  withLimit,
} from "../inspector/model";
import type {
  DerivedValue,
  EnableStorageAction,
  EntitySchema,
  FieldAvailability,
  FieldDescriptor,
  MemberCapabilities,
  RecordRef,
} from "../ipc/types";
import { Glide } from "../ui/Glide";
import { DerivedSection } from "./DerivedSection";
import { MemberAccordion, type MemberSlotGroup, shouldUseMemberAccordion } from "./MemberAccordion";
import {
  AvailabilityRow,
  SavedRow,
  ValueRow,
  type ValueSource,
  fallbackRevertValue,
  openControl,
  undoStorageLabel,
} from "./ValueRow";
import {
  type FieldLimit,
  type NameEntry,
  type Named,
  type OutcomeNote,
  type OutcomePiece,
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

const NO_AVAILABILITY: Readonly<Record<string, FieldAvailability>> = {};
const NO_DERIVED: readonly DerivedValue[] = [];
const NOOP_CHANGE = () => {};

export interface ValueRowsProps {
  readonly schema: EntitySchema;
  readonly base: Readonly<Record<string, FieldValue>>;
  readonly values: Readonly<Record<string, FieldValue>>;
  readonly limits: Readonly<Record<string, FieldLimit>>;
  readonly memberCapabilities?: MemberCapabilities;
  readonly availability?: Readonly<Record<string, FieldAvailability>>;
  readonly beforeAvailability?: Readonly<Record<string, FieldAvailability>>;
  readonly derived?: readonly DerivedValue[];
  readonly beforeDerived?: readonly DerivedValue[];
  readonly afterDerived?: readonly DerivedValue[] | null;
  readonly names: ReadonlyMap<string, readonly NameEntry[]>;
  /** The record before and after, whose own names for what they hold come first. */
  readonly named?: readonly RecordDetail[];
  /** Where pictures are read from. Without it, a pictured value is chosen from a list. */
  readonly pictures?: PictureSource;
  readonly memberTitles: readonly string[];
  readonly memberPieces?: readonly OutcomePiece[];
  /** True when memberTitles and memberPieces already reflect after order from change_preview. */
  readonly memberOrderApplied?: boolean;
  /** True when after.record.fields already reflects after order from change_preview. */
  readonly memberAfterReady?: boolean;
  readonly notes: readonly OutcomeNote[];
  readonly errors: Readonly<Record<string, string>>;
  readonly source: ValueSource;
  /** Lists just these values, without technical details. */
  readonly only?: ReadonlySet<string>;
  readonly locked: boolean;
  /** True when `locked` only lasts until a save or refresh finishes. */
  readonly waiting?: boolean;
  /** Shows what was saved as plain labels, with nothing to change. */
  readonly saved?: boolean;
  readonly highlight: Highlight;
  /** Opens this value's control. Each new object opens it again. */
  readonly opening?: { readonly field: string } | null;
  readonly onFocusField?: (field: string) => void;
  readonly onJump?: (target: RecordRef, label?: string) => void;
  readonly linkableSchemas?: ReadonlySet<string>;
  readonly onChange?: (field: string, value: FieldValue) => void;
  readonly onClearField?: (field: string) => void;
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

/** The short label needs a group or member heading above it to make sense. */
const rowLabel = ({ label, display }: FieldDescriptor) =>
  (display?.group || display?.member != null ? display.short_label : null) ?? label;

/** The number itself, with its name when no control above shows it. */
function rawValue(value: FieldValue | undefined, names?: readonly Named[]): string {
  const raw = value?.kind === "entity_ref" ? value.value : numberIn(value);
  const named = names?.find((entry) => entry.value === raw);
  if (named) return `${named.value}, ${named.name}`;
  if (typeof raw === "string") return raw;
  if (value?.kind !== "bytes" || value.value.length <= SHOWN_BYTES) return shownValue(value, names);
  const start = formatBytes(value.value.slice(0, SHOWN_BYTES));
  return `${start} … (${value.value.length.toLocaleString("en-US")} bytes)`;
}

const isUnavailable = (
  avail?: FieldAvailability,
): avail is Exclude<FieldAvailability, { readonly state: "stored" }> =>
  avail !== undefined && avail.state !== "stored";

/** Whether a problem with this value has a row to show it. Technical details list only what is set. */
export const hasRow = (
  { display, constraints }: FieldDescriptor,
  availability?: FieldAvailability,
): boolean =>
  !constraints.readonly && !(display?.technical === true && isUnavailable(availability));

/** Collects visible member fields per slot in profile order. */
function collectMemberSlots(
  p: ValueRowsProps,
  present: readonly FieldDescriptor[],
  availability: Readonly<Record<string, FieldAvailability>>,
): readonly MemberSlotGroup[] {
  const bySlot = new Map<number, { fixed: string[]; fields: FieldDescriptor[] }>();
  for (const field of present) {
    const { technical = false, member = null } = field.display ?? {};
    if (member === null) continue;
    const unavailable = isUnavailable(availability[field.name]);
    if (
      p.only ? !p.only.has(field.name) : technical || (field.constraints.readonly && !unavailable)
    )
      continue;
    const entry = bySlot.get(member) ?? { fixed: [], fields: [] };
    bySlot.set(member, entry);
    const limit = p.limits[field.name];
    const value = p.values[field.name];
    if (!unavailable && isOnlyChoice(limit, p.base[field.name], value)) {
      entry.fixed.push(limit?.reason ?? `${rowLabel(field)} ${value?.value}`);
    } else {
      entry.fields.push(field);
    }
  }
  return [...bySlot.entries()]
    .sort(([a], [b]) => a - b)
    .map(([slot, { fixed, fields }]) => ({ slot, fixed, fields }));
}

/** Splits fields into groups, both in the order the profile lists them. */
function groupFields(
  p: ValueRowsProps,
  present: readonly FieldDescriptor[],
  availability: Readonly<Record<string, FieldAvailability>>,
  skipMembers: boolean,
  displayValueOf: (name: string) => FieldValue | undefined,
): readonly Group[] {
  const groups = new Map<string, Group>();
  const members = new Set(present.flatMap((f) => f.display?.member ?? []));
  const orderField = skipMembers ? (p.schema.members?.order_field ?? null) : null;
  for (const field of present) {
    const { technical = false, group = null, member: slot = null } = field.display ?? {};
    if (skipMembers && (slot !== null || field.name === orderField)) continue;
    const unavailable = isUnavailable(availability[field.name]);
    if (
      p.only ? !p.only.has(field.name) : technical || (field.constraints.readonly && !unavailable)
    )
      continue;
    const member = members.size > 1 ? slot : null;
    const key = JSON.stringify([group, member]);
    const title = member === null ? group : (p.memberTitles[member] ?? memberName(group, member));
    const found = groups.get(key) ?? { key, title, fixed: [], fields: [] };
    groups.set(key, found);

    const limit = p.limits[field.name];
    const shown = displayValueOf(field.name);
    if (!unavailable && isOnlyChoice(limit, p.base[field.name], shown))
      found.fixed.push(limit?.reason ?? `${rowLabel(field)} ${shown?.value}`);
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
  const [localOpening, setLocalOpening] = useState<{ readonly field: string } | null>(null);
  const opening = p.opening ?? localOpening;
  const focusField = p.onFocusField ?? ((field: string) => setLocalOpening({ field }));
  const [lastOpening, setLastOpening] = useState(opening);
  const availability = p.availability ?? NO_AVAILABILITY;
  const beforeAvailability = p.beforeAvailability ?? NO_AVAILABILITY;
  const beforeDerived = p.beforeDerived ?? p.derived ?? NO_DERIVED;
  const afterDerived = p.afterDerived ?? null;
  const accordionDerived =
    afterDerived !== null ? [...beforeDerived, ...afterDerived] : beforeDerived;
  const present = p.schema.fields.filter(
    (f) => Object.hasOwn(p.values, f.name) || Object.hasOwn(availability, f.name),
  );
  const memberSlots = collectMemberSlots(p, present, availability);
  const orderFieldName = p.schema.members?.order_field ?? null;
  const countFieldName = p.schema.members?.count_field ?? null;
  const orderVal = orderFieldName ? p.values[orderFieldName] : undefined;
  const orderBase = orderFieldName ? p.base[orderFieldName] : undefined;
  const orderDirty =
    orderFieldName !== null && orderVal?.kind === "list" && !fieldValuesEqual(orderBase, orderVal);
  const syncedOrderCount = orderDirty && orderVal?.kind === "list" ? orderVal.value.length : null;
  const displayValueOf = (fieldName: string): FieldValue | undefined => {
    const rawVal = p.values[fieldName];
    if (
      syncedOrderCount !== null &&
      fieldName === countFieldName &&
      rawVal &&
      isNumberKind(rawVal.kind)
    ) {
      return { kind: rawVal.kind, value: syncedOrderCount };
    }
    return rawVal;
  };
  const onlyTouchesMembers =
    !p.only || memberSlots.length > 0 || (orderFieldName !== null && p.only.has(orderFieldName));
  const allowMemberMutation = !p.only || (orderFieldName !== null && p.only.has(orderFieldName));
  const slotsOnly = Boolean(p.only) && !allowMemberMutation;
  const useAccordion =
    onlyTouchesMembers &&
    shouldUseMemberAccordion(p.schema.members, memberSlots, availability, accordionDerived);
  const groups = groupFields(p, present, availability, useAccordion, displayValueOf);
  const visibleGroupFields = new Set(groups.flatMap((g) => g.fields.map((f) => f.name)));
  const surfacedNotes = useAccordion
    ? p.notes.filter(
        (note) =>
          note.field === orderFieldName ||
          (note.field === countFieldName && !visibleGroupFields.has(countFieldName)),
      )
    : [];
  const namesOf = (field: FieldDescriptor) => namesFor(field, p.names, p.named ?? []);

  const readOnly = Boolean(p.saved) || (p.locked && !p.waiting) || !p.onChange;

  const stagedUpgrades: {
    readonly action: EnableStorageAction;
    readonly baseValue: FieldValue | undefined;
    readonly revertValue: FieldValue | null;
  }[] = [];
  if (!readOnly) {
    const seenActions = new Set<string>();
    for (const [fieldName, beforeAvail] of Object.entries(beforeAvailability)) {
      if (beforeAvail.state !== "can_be_stored" || !beforeAvail.enable_action) continue;
      const action = beforeAvail.enable_action;
      if (seenActions.has(action.field)) continue;
      // Only show this bar once preview resolved and replaced AvailabilityRow with live ValueRows.
      if (isUnavailable(availability[fieldName])) continue;
      if (
        !fieldValuesEqual(p.values[action.field], action.value) ||
        fieldValuesEqual(p.base[action.field], action.value)
      ) {
        continue;
      }
      const baseValue = p.base[action.field];
      const revertValue = baseValue ?? fallbackRevertValue(action.value);
      if (baseValue === undefined && !p.onClearField && revertValue === null) continue;
      seenActions.add(action.field);
      stagedUpgrades.push({ action, baseValue, revertValue });
    }
  }

  const row = (field: FieldDescriptor) => {
    const avail = availability[field.name];
    const syncedFromOrder = syncedOrderCount !== null && field.name === countFieldName;
    const baseLimited = { ...withLimit(field, p.limits[field.name]), label: rowLabel(field) };
    const limited = syncedFromOrder
      ? { ...baseLimited, constraints: { ...baseLimited.constraints, readonly: true } }
      : baseLimited;
    if (isUnavailable(avail)) {
      const action = avail.state === "can_be_stored" ? (avail.enable_action ?? null) : null;
      return (
        <AvailabilityRow
          key={field.name}
          field={limited}
          availability={avail}
          value={p.values[field.name]}
          names={namesOf(field)}
          error={p.errors[field.name]}
          source={p.source}
          locked={p.locked}
          actionValue={action ? p.values[action.field] : undefined}
          actionBase={action ? p.base[action.field] : undefined}
          onEnable={readOnly ? undefined : p.onChange}
          onClearField={readOnly ? undefined : p.onClearField}
        />
      );
    }
    const value = displayValueOf(field.name);
    if (!value) return null;
    const shared = {
      field: limited,
      base: p.base[field.name],
      value,
      names: namesOf(field),
    };
    if (p.saved) return <SavedRow key={field.name} {...shared} />;
    const keepsText = value.kind === "pointer" || value.kind === "bytes" || value.kind === "list";
    const fieldNotes = p.notes.filter(
      (note) => note.field === field.name && !surfacedNotes.includes(note),
    );
    const notes = syncedFromOrder
      ? [...fieldNotes, { field: field.name, text: "Updated from member order.", offer: null }]
      : fieldNotes;
    return (
      <ValueRow
        key={keepsText ? `${field.name}:${p.epoch ?? 0}` : field.name}
        {...shared}
        pictures={p.pictures}
        notes={notes}
        error={p.errors[field.name]}
        source={p.source}
        locked={p.locked || !p.onChange}
        highlight={p.highlight}
        onChange={p.onChange ?? NOOP_CHANGE}
        onRawError={p.onRawError}
        onJump={p.onJump}
        linkableSchemas={p.linkableSchemas}
      />
    );
  };

  const details = p.only ? [] : present.filter((f) => Object.hasOwn(p.values, f.name));
  const editable = details.filter(
    (f) =>
      f.display?.technical &&
      !f.constraints.readonly &&
      !isUnavailable(availability[f.name]) &&
      !(useAccordion && f.name === orderFieldName),
  );
  const raw = details.filter(
    (f) => (f.constraints.readonly && !isUnavailable(availability[f.name])) || namesOf(f),
  );
  if (opening !== lastOpening) {
    setLastOpening(opening);
    if (editable.some((f) => f.name === opening?.field)) {
      setOpened(true);
      setSkipAnimation(true);
    }
  }
  useEffect(() => {
    if (!opening) return;
    // By the next frame Technical details or an accordion panel has its full height.
    const frame = requestAnimationFrame(() => {
      const rows = root.current?.querySelectorAll<HTMLElement>("[data-field]") ?? [];
      const found = [...rows].find(({ dataset }) => dataset.field === opening.field);
      if (found) openControl(found);
      setSkipAnimation(false);
    });
    return () => cancelAnimationFrame(frame);
  }, [opening]);
  // An error must stay in sight, and a record with nothing else to show starts open.
  const hasVisibleContent = groups.length > 0 || useAccordion;
  const open = editable.some((f) => p.errors[f.name]) || (opened ?? !hasVisibleContent);
  const memberSectionHeading = p.schema.members?.label;
  const mergedWithGroup =
    useAccordion && memberSectionHeading
      ? groups.findIndex((g) => g.title === memberSectionHeading)
      : -1;

  const renderedSlots = useAccordion ? new Set(memberSlots.map((s) => s.slot)) : null;
  const isTopDerived = (d: DerivedValue) =>
    renderedSlots === null || d.member == null || !renderedSlots.has(d.member);
  const topBeforeDerived = beforeDerived.filter(isTopDerived);
  const topAfterDerived = afterDerived !== null ? afterDerived.filter(isTopDerived) : null;

  const accordionNode =
    useAccordion && p.schema.members ? (
      <MemberAccordion
        members={p.schema.members}
        memberCapabilities={p.memberCapabilities}
        slots={memberSlots}
        memberTitles={p.memberTitles}
        memberPieces={p.memberPieces}
        orderApplied={p.memberOrderApplied}
        afterReady={p.memberAfterReady}
        pictures={p.pictures}
        base={p.base}
        values={p.values}
        limits={p.limits}
        errors={p.errors}
        source={p.source}
        locked={p.locked}
        readOnly={readOnly}
        allowMutation={allowMemberMutation}
        slotsOnly={slotsOnly}
        orderNotes={surfacedNotes}
        opening={opening}
        onChange={readOnly ? undefined : p.onChange}
        renderRow={row}
        renderDerived={(slot) => {
          const slotBefore = beforeDerived.filter((d) => d.member === slot);
          const slotAfter =
            afterDerived !== null ? afterDerived.filter((d) => d.member === slot) : null;
          if (slotBefore.length === 0 && (slotAfter?.length ?? 0) === 0) return null;
          return (
            <DerivedSection
              before={slotBefore}
              after={slotAfter}
              onFocusField={focusField}
              onJump={p.onJump}
              linkableSchemas={p.linkableSchemas}
            />
          );
        }}
      />
    ) : null;

  return (
    <div ref={root} className="crt-values">
      <Glide to="[data-glide]" />
      {stagedUpgrades.map(({ action, baseValue, revertValue }) => (
        <div key={action.field} className="crt-storage-pending">
          <span className="crt-value-pending crt-voice-names" data-source={p.source}>
            Pending
          </span>
          <span className="crt-storage-pending-label crt-voice-reads">
            {action.impact || action.label}
          </span>
          <Button
            type="button"
            variant="secondary"
            size="sm"
            disabled={p.locked}
            aria-label={undoStorageLabel(action.label)}
            onClick={() => {
              if (baseValue !== undefined) p.onChange?.(action.field, baseValue);
              else if (p.onClearField) p.onClearField(action.field);
              else if (revertValue !== null) p.onChange?.(action.field, revertValue);
            }}
          >
            Undo
          </Button>
        </div>
      ))}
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
          {mergedWithGroup === i && accordionNode}
        </div>
      ))}
      {accordionNode && mergedWithGroup === -1 && (
        <section aria-labelledby={memberSectionHeading ? `${id}-members` : undefined}>
          {memberSectionHeading && (
            <div id={`${id}-members`} className="crt-value-heading">
              <h4>{memberSectionHeading}</h4>
            </div>
          )}
          {accordionNode}
        </section>
      )}
      {(topBeforeDerived.length > 0 || (topAfterDerived?.length ?? 0) > 0) && (
        <DerivedSection
          before={topBeforeDerived}
          after={topAfterDerived}
          onFocusField={focusField}
          onJump={p.onJump}
          linkableSchemas={p.linkableSchemas}
        />
      )}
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
                        displayValueOf(field.name),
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
