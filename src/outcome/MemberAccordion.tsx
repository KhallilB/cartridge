import { Button } from "@kb.ui/react";
import { type KeyboardEvent, type ReactNode, useId, useRef, useState } from "react";
import {
  type FieldValue,
  fieldValuesEqual,
  resolveMemberCapabilities,
  resolveMemberCapacity,
} from "../inspector/model";
import type {
  DerivedValue,
  FieldAvailability,
  FieldDescriptor,
  FieldLimit,
  MemberCapabilities,
  MemberSchema,
} from "../ipc/types";
import { ActionTooltip } from "../ui/ActionTooltip";
import { Sprite } from "./Sprite";
import type { ValueSource } from "./ValueRow";
import {
  type OutcomeNote,
  type OutcomePicture,
  type OutcomePiece,
  memberName,
  numberIn,
  partInWords,
} from "./model";
import { type PictureSource, usePictures } from "./usePictures";

export interface MemberSlotGroup {
  readonly slot: number;
  readonly fixed: readonly string[];
  readonly fields: readonly FieldDescriptor[];
}

export interface MemberAccordionProps {
  readonly members: MemberSchema;
  readonly memberCapabilities?: MemberCapabilities;
  readonly slots: readonly MemberSlotGroup[];
  readonly memberTitles: readonly string[];
  readonly memberPieces?: readonly OutcomePiece[];
  /** True when memberTitles and memberPieces already reflect after order from change_preview. */
  readonly orderApplied?: boolean;
  /** True when after.record.fields already reflects after order from change_preview. */
  readonly afterReady?: boolean;
  readonly pictures?: PictureSource;
  readonly base: Readonly<Record<string, FieldValue>>;
  readonly values: Readonly<Record<string, FieldValue>>;
  readonly limits?: Readonly<Record<string, FieldLimit>>;
  readonly errors?: Readonly<Record<string, string>>;
  readonly source: ValueSource;
  readonly locked?: boolean;
  readonly readOnly?: boolean;
  readonly allowMutation?: boolean;
  readonly slotsOnly?: boolean;
  readonly orderNotes?: readonly OutcomeNote[];
  readonly opening?: { readonly field: string } | null;
  readonly onChange?: (field: string, value: FieldValue) => void;
  readonly renderRow: (field: FieldDescriptor) => ReactNode;
  readonly renderDerived?: (slot: number) => ReactNode;
}

const NO_ERRORS: Readonly<Record<string, string>> = {};
const NO_LIMITS: Readonly<Record<string, FieldLimit>> = {};
const NO_NOTES: readonly OutcomeNote[] = [];

/** True when profile declares atomic member add, remove, or reorder via order_field. */
export function hasMemberMutation(members: MemberSchema | null | undefined): boolean {
  return Boolean(
    members?.order_field && (members.can_add || members.can_remove || members.can_reorder),
  );
}

/** True when member mutation is enabled or a member has >2 fields, sub-groups, lists, or extra states. */
export function shouldUseMemberAccordion(
  members: MemberSchema | null | undefined,
  slots: readonly MemberSlotGroup[],
  availability: Readonly<Record<string, FieldAvailability>>,
  derived: readonly DerivedValue[],
): boolean {
  if (!members) return false;
  if (hasMemberMutation(members)) return true;
  if (slots.length === 0) return false;
  for (const { slot, fields } of slots) {
    if (fields.length > 2) return true;
    const subGroups = new Set(fields.flatMap((f) => f.display?.member_group ?? []));
    if (subGroups.size > 1) return true;
    if (fields.some((f) => f.field_type.kind === "list")) return true;
    if (
      fields.some((f) => {
        const avail = availability[f.name];
        return avail !== undefined && avail.state !== "stored";
      })
    ) {
      return true;
    }
    if (derived.some((d) => d.member === slot)) return true;
  }
  return false;
}

function readOrderList(val: FieldValue | undefined): number[] | null {
  if (val?.kind !== "list") return null;
  const out: number[] = [];
  for (const item of val.value) {
    const n = numberIn(item);
    if (n === null) return null;
    out.push(n);
  }
  return out;
}

function toOrderValue(order: readonly number[]): FieldValue {
  return { kind: "list", value: order.map((value) => ({ kind: "u8", value })) };
}

function moveEntry<T>(items: readonly T[], from: number, to: number): T[] {
  const next = [...items];
  const [moved] = next.splice(from, 1);
  if (moved !== undefined) next.splice(to, 0, moved);
  return next;
}

function MemberSprite({
  picture,
  source,
}: {
  readonly picture: OutcomePicture;
  readonly source: PictureSource;
}) {
  const image = usePictures(source.client, source.projectId, source.rev, picture.set, [
    picture.id,
  ]).get(picture.id);
  if (image === null) return null;
  return (
    <span className="crt-member-sprite">
      <Sprite image={image} scale={0.5} />
    </span>
  );
}

interface SubGroup {
  readonly key: string;
  readonly heading: string | null;
  readonly fields: readonly FieldDescriptor[];
}

function orderMemberGroups(
  fields: readonly FieldDescriptor[],
  declaredOrder: readonly string[],
): readonly SubGroup[] {
  const byGroup = new Map<string | null, FieldDescriptor[]>();
  for (const field of fields) {
    const key = field.display?.member_group ?? null;
    const list = byGroup.get(key) ?? [];
    list.push(field);
    byGroup.set(key, list);
  }
  const ordered: SubGroup[] = [];
  const ungrouped = byGroup.get(null);
  if (ungrouped?.length) {
    ordered.push({ key: "__ungrouped__", heading: null, fields: ungrouped });
    byGroup.delete(null);
  }
  for (const name of declaredOrder) {
    const groupFields = byGroup.get(name);
    if (groupFields?.length) {
      ordered.push({ key: name, heading: name, fields: groupFields });
      byGroup.delete(name);
    }
  }
  for (const [name, groupFields] of byGroup.entries()) {
    if (name !== null && groupFields.length) {
      ordered.push({ key: name, heading: name, fields: groupFields });
    }
  }
  return ordered;
}

/** One-at-a-time member editor with 1-line summaries, sub-groups, and atomic add/remove/reorder. */
export function MemberAccordion(p: MemberAccordionProps) {
  const {
    members,
    memberCapabilities,
    slots,
    memberTitles,
    memberPieces,
    orderApplied = false,
    afterReady = orderApplied,
    pictures,
    base,
    values,
    limits = NO_LIMITS,
    errors = NO_ERRORS,
    source,
    locked = false,
    readOnly = false,
    allowMutation = true,
    slotsOnly = false,
    orderNotes = NO_NOTES,
    opening,
    onChange,
  } = p;
  const id = useId();
  const itemRefs = useRef(new Map<number, HTMLDivElement>());
  const addBtnRef = useRef<HTMLButtonElement>(null);
  const [openKey, setOpenKey] = useState<string | null>(() =>
    slots[0] ? `slot-${slots[0].slot}` : null,
  );
  const [lastOpening, setLastOpening] = useState(opening ?? null);
  const [announcement, setAnnouncement] = useState("");

  if ((opening ?? null) !== lastOpening) {
    setLastOpening(opening ?? null);
    if (opening) {
      const match = slots.find(({ fields }) => fields.some((f) => f.name === opening.field));
      if (match) setOpenKey(`slot-${match.slot}`);
    }
  }

  const orderField = members.order_field ?? null;
  const { minCount, maxCount, sentinel, countLimit } = resolveMemberCapacity(members, limits);
  const slotByIndex = new Map(slots.map((s) => [s.slot, s]));
  const fallbackOrder =
    slots.length > 0
      ? slots.map((s) => s.slot)
      : Array.from({ length: memberPieces?.length ?? memberTitles.length }, (_, i) => i);
  const baseOrder = (orderField ? readOrderList(base[orderField]) : null) ?? fallbackOrder;
  const currentOrder = (orderField ? readOrderList(values[orderField]) : null) ?? baseOrder;
  const orderDirty =
    orderField !== null &&
    (currentOrder.length !== baseOrder.length || currentOrder.some((v, i) => v !== baseOrder[i]));

  const effectiveCaps = resolveMemberCapabilities(members, memberCapabilities);
  const canMutate = allowMutation && !readOnly && orderField !== null && Boolean(onChange);
  const showAdd = canMutate && (Boolean(members.can_add) || Boolean(memberCapabilities?.can_add));
  const showRemove =
    canMutate && (Boolean(members.can_remove) || Boolean(memberCapabilities?.can_remove));
  const showReorder =
    canMutate && (Boolean(members.can_reorder) || Boolean(memberCapabilities?.can_reorder));
  const canAdd = canMutate && effectiveCaps.canAdd;
  const canRemove = canMutate && effectiveCaps.canRemove;
  const canReorder = canMutate && effectiveCaps.canReorder;
  const atMax = currentOrder.length >= maxCount;
  const atMin = currentOrder.length <= minCount;
  const itemWord = members.item_label.toLowerCase();
  const addDisabledReason = !canAdd
    ? (effectiveCaps.resizeReason ?? "Can't add members")
    : atMax
      ? (countLimit?.reason ?? effectiveCaps.resizeReason ?? "Maximum reached")
      : null;
  const minLimitedByRecord = countLimit?.min != null && countLimit.min > members.min_count;
  const removeDisabledReason = !canRemove
    ? (effectiveCaps.resizeReason ?? "Can't remove members")
    : atMin
      ? minLimitedByRecord && countLimit?.reason
        ? countLimit.reason
        : `Needs at least ${minCount} ${minCount === 1 ? itemWord : `${itemWord}s`}`
      : null;
  const reorderDisabledReason = !canReorder
    ? (effectiveCaps.resizeReason ?? "Can't reorder members")
    : null;

  let newOrdinal = 0;
  const allEntries = currentOrder.map((sourceSlot, pos) => {
    const isNew = sourceSlot === sentinel;
    const key = isNew ? `new-${newOrdinal++}` : `slot-${sourceSlot}`;
    const piece = orderApplied
      ? memberPieces?.[pos]
      : isNew
        ? undefined
        : memberPieces?.[sourceSlot];
    const hasTitle = orderApplied
      ? memberTitles[pos] !== undefined
      : !isNew && memberTitles[sourceSlot] !== undefined;
    const rawTitle = orderApplied
      ? (memberTitles[pos] ?? (isNew ? `New ${itemWord}` : memberName(members.item_label, pos)))
      : isNew
        ? `New ${itemWord}`
        : (memberTitles[sourceSlot] ?? memberName(members.item_label, sourceSlot));
    const stripped = rawTitle.replace(/^\d+\.\s+/, "");
    const prefix = `${pos + 1}. `;
    const title =
      hasTitle || isNew || orderDirty
        ? rawTitle.startsWith(prefix)
          ? rawTitle
          : `${prefix}${stripped}`
        : rawTitle;
    const cleanName = stripped || memberName(members.item_label, pos);
    const slotGroup = !orderDirty
      ? slotByIndex.get(sourceSlot)
      : isNew
        ? afterReady
          ? slotByIndex.get(pos)
          : undefined
        : sourceSlot === pos
          ? slotByIndex.get(pos)
          : undefined;
    const moved = orderDirty && !isNew && sourceSlot !== pos;
    return { key, pos, sourceSlot, isNew, moved, piece, title, cleanName, slotGroup };
  });
  const entries = slotsOnly ? allEntries.filter((e) => e.slotGroup !== undefined) : allEntries;

  const activeKey = openKey !== null && entries.some((e) => e.key === openKey) ? openKey : null;
  const declaredGroups = members.groups ?? [];
  const orderError = orderField ? errors[orderField] : undefined;
  const addReasonId = `${id}-add-reason`;
  const removeReasonId = `${id}-remove-reason`;
  const reorderReasonId = `${id}-reorder-reason`;
  const sharedRemoveWithAdd =
    showAdd && removeDisabledReason !== null && removeDisabledReason === addDisabledReason;
  const removeDescribedBy = removeDisabledReason
    ? sharedRemoveWithAdd
      ? addReasonId
      : removeReasonId
    : undefined;
  const reorderDescribedBy = reorderDisabledReason
    ? showAdd && reorderDisabledReason === addDisabledReason
      ? addReasonId
      : showRemove && reorderDisabledReason === removeDisabledReason
        ? removeReasonId
        : reorderReasonId
    : undefined;

  const emitOrder = (next: readonly number[]) => {
    if (orderField && onChange) onChange(orderField, toOrderValue(next));
  };

  const focusTrigger = (pos: number) => {
    requestAnimationFrame(() => {
      itemRefs.current.get(pos)?.querySelector<HTMLElement>(".crt-member-trigger")?.focus();
    });
  };

  const focusActionOrTrigger = (pos: number, selector: string) => {
    requestAnimationFrame(() => {
      const item = itemRefs.current.get(pos);
      const target = item?.querySelector<HTMLButtonElement>(selector);
      if (target && !target.disabled) target.focus();
      else item?.querySelector<HTMLElement>(".crt-member-trigger")?.focus();
    });
  };

  const moveMember = (from: number, to: number, focusTarget: "trigger" | "up" | "down") => {
    if (!canReorder || locked || from === to || to < 0 || to >= currentOrder.length) return;
    // Swapping two unsaved sentinel entries is a no-op on the wire until saved.
    if (currentOrder[from] === currentOrder[to]) return;
    const movedName = allEntries[from]?.cleanName ?? itemWord;
    const next = moveEntry(currentOrder, from, to);
    emitOrder(next);
    setAnnouncement(`Moved ${movedName} to position ${to + 1} of ${next.length}.`);
    if (focusTarget === "trigger") focusTrigger(to);
    else if (focusTarget === "up") focusActionOrTrigger(to, ".crt-member-move-up");
    else focusActionOrTrigger(to, ".crt-member-move-down");
  };

  const removeMember = (pos: number) => {
    if (!canRemove || locked || atMin) return;
    const removedName = allEntries[pos]?.cleanName ?? itemWord;
    const next = currentOrder.filter((_, i) => i !== pos);
    emitOrder(next);
    setAnnouncement(
      `Removed ${removedName} from position ${pos + 1}. ${next.length} ${next.length === 1 ? itemWord : `${itemWord}s`} remaining.`,
    );
    if (next.length > 0) focusTrigger(Math.min(pos, next.length - 1));
    else requestAnimationFrame(() => addBtnRef.current?.focus());
  };

  const addMember = () => {
    if (!canAdd || locked || atMax) return;
    const next = [...currentOrder, sentinel];
    emitOrder(next);
    setAnnouncement(`Added ${itemWord} at position ${next.length}.`);
    focusTrigger(next.length - 1);
  };

  const undoOrder = () => {
    if (!canMutate || locked || !orderDirty) return;
    emitOrder(baseOrder);
    setAnnouncement(`Restored ${members.label.toLowerCase()} order.`);
  };

  const onHeaderKeyDown = (pos: number, e: KeyboardEvent<HTMLDivElement>) => {
    if (!canReorder || locked || !e.altKey) return;
    if (e.key === "ArrowUp" && pos > 0) {
      e.preventDefault();
      e.stopPropagation();
      moveMember(pos, pos - 1, "trigger");
    } else if (e.key === "ArrowDown" && pos < currentOrder.length - 1) {
      e.preventDefault();
      e.stopPropagation();
      moveMember(pos, pos + 1, "trigger");
    }
  };

  return (
    <fieldset className="crt-member-accordion" aria-label={members.label}>
      {entries.map(({ key, pos, sourceSlot, isNew, moved, piece, title, cleanName, slotGroup }) => {
        const isOpen = activeKey === key;
        const triggerId = `${id}-trigger-${pos}`;
        const panelId = `${id}-panel-${pos}`;
        const fixed = slotGroup?.fixed ?? [];
        const fields = slotGroup?.fields ?? [];
        const primary = piece?.details[0] ? partInWords(piece.details[0]) : null;
        const summary = piece?.summary?.trim() || null;
        const dirty = fields.some(
          (f) =>
            Object.hasOwn(values, f.name) &&
            base[f.name] !== undefined &&
            !fieldValuesEqual(base[f.name], values[f.name]),
        );
        const errorCount = fields.filter((f) => Boolean(errors[f.name])).length;
        const hasError = errorCount > 0;
        const subGroups = orderMemberGroups(fields, declaredGroups);
        const showRowActions = showReorder || showRemove;
        const derivedSlot = slotGroup ? slotGroup.slot : null;

        return (
          <div
            key={key}
            ref={(el) => {
              if (el) itemRefs.current.set(pos, el);
              else itemRefs.current.delete(pos);
            }}
            className="crt-member-item"
            data-member={pos}
            data-open={isOpen || undefined}
            data-invalid={hasError || undefined}
            data-pending={isNew || moved ? "true" : undefined}
            data-source={isNew || moved ? source : undefined}
          >
            <div className="crt-member-header" onKeyDown={(e) => onHeaderKeyDown(pos, e)}>
              <button
                id={triggerId}
                type="button"
                className="crt-member-trigger"
                aria-expanded={isOpen}
                aria-controls={panelId}
                onClick={() => setOpenKey(isOpen ? null : key)}
              >
                {pictures && piece?.picture && (
                  <MemberSprite picture={piece.picture} source={pictures} />
                )}
                <span className="crt-member-title crt-voice-names crt-one-line">{title}</span>
                {primary && <span className="crt-member-primary crt-voice-counts">{primary}</span>}
                {summary && (
                  <span className="crt-member-summary crt-voice-reads crt-one-line">{summary}</span>
                )}
                <span className="crt-member-tail">
                  {hasError && (
                    <span className="crt-member-mark crt-member-error-mark crt-voice-names">
                      <span aria-hidden="true">! </span>
                      {errorCount === 1 ? "Error" : `${errorCount} errors`}
                    </span>
                  )}
                  {isNew && (
                    <span className="crt-member-mark crt-voice-names" data-source={source}>
                      New
                    </span>
                  )}
                  {moved && (
                    <span className="crt-member-mark crt-voice-names" data-source={source}>
                      Moved
                    </span>
                  )}
                  {dirty && !isNew && !moved && (
                    <span className="crt-member-mark crt-voice-names" data-source={source}>
                      {source === "agent" ? "Suggested" : "Edited"}
                    </span>
                  )}
                  <span className="crt-member-chevron" aria-hidden="true">
                    {isOpen ? "▾" : "▸"}
                  </span>
                </span>
              </button>
              {showRowActions && (
                <div className="crt-member-actions">
                  {showReorder && (
                    <>
                      <ActionTooltip
                        label={reorderDisabledReason ?? "Move up"}
                        shortcut={reorderDisabledReason ? undefined : "Alt+↑"}
                      >
                        <button
                          type="button"
                          className="crt-ordered-btn crt-member-move-up"
                          aria-label={`Move ${cleanName} (position ${pos + 1}) up`}
                          aria-describedby={reorderDescribedBy}
                          disabled={
                            locked ||
                            !canReorder ||
                            currentOrder.length <= 1 ||
                            pos === 0 ||
                            (isNew && currentOrder[pos - 1] === sentinel)
                          }
                          onClick={() => moveMember(pos, pos - 1, "up")}
                        >
                          <span aria-hidden="true">↑</span>
                        </button>
                      </ActionTooltip>
                      <ActionTooltip
                        label={reorderDisabledReason ?? "Move down"}
                        shortcut={reorderDisabledReason ? undefined : "Alt+↓"}
                      >
                        <button
                          type="button"
                          className="crt-ordered-btn crt-member-move-down"
                          aria-label={`Move ${cleanName} (position ${pos + 1}) down`}
                          aria-describedby={reorderDescribedBy}
                          disabled={
                            locked ||
                            !canReorder ||
                            currentOrder.length <= 1 ||
                            pos === currentOrder.length - 1 ||
                            (isNew && currentOrder[pos + 1] === sentinel)
                          }
                          onClick={() => moveMember(pos, pos + 1, "down")}
                        >
                          <span aria-hidden="true">↓</span>
                        </button>
                      </ActionTooltip>
                    </>
                  )}
                  {showRemove && (
                    <ActionTooltip label={removeDisabledReason ?? `Remove ${itemWord}`}>
                      <button
                        type="button"
                        className="crt-ordered-btn crt-ordered-remove"
                        aria-label={`Remove ${cleanName} (position ${pos + 1})`}
                        aria-describedby={removeDescribedBy}
                        disabled={locked || atMin || !canRemove}
                        onClick={() => removeMember(pos)}
                      >
                        <span aria-hidden="true">×</span>
                      </button>
                    </ActionTooltip>
                  )}
                </div>
              )}
            </div>
            <section
              id={panelId}
              aria-labelledby={triggerId}
              className="crt-member-panel"
              hidden={!isOpen}
            >
              {moved && (
                <p className="crt-member-pending-note crt-voice-reads">
                  Moved from position {sourceSlot + 1}. Save order before editing its values.
                </p>
              )}
              {isNew && fields.length === 0 && (
                <p className="crt-member-pending-note crt-voice-reads">
                  New {itemWord} will be added with default values when saved.
                </p>
              )}
              {fixed.length > 0 && (
                <p className="crt-member-fixed crt-voice-reads">{fixed.join(", ")}</p>
              )}
              {subGroups.map((sub, i) => {
                const headingId = sub.heading ? `${panelId}-g-${i}` : undefined;
                return (
                  <div
                    key={sub.key}
                    className="crt-member-group"
                    role={sub.heading ? "group" : undefined}
                    aria-labelledby={headingId}
                  >
                    {sub.heading && (
                      <h5 id={headingId} className="crt-member-group-heading crt-voice-names">
                        {sub.heading}
                      </h5>
                    )}
                    {sub.fields.map((field) => p.renderRow(field))}
                  </div>
                );
              })}
              {derivedSlot !== null && p.renderDerived?.(derivedSlot)}
            </section>
          </div>
        );
      })}
      {(showAdd ||
        (showRemove && removeDisabledReason !== null) ||
        (showReorder && reorderDisabledReason !== null) ||
        (orderDirty && canMutate)) && (
        <div className="crt-member-foot">
          {showAdd && (
            <div className="crt-member-add-row">
              <Button
                ref={addBtnRef}
                type="button"
                variant="secondary"
                size="sm"
                disabled={locked || atMax || !canAdd}
                aria-describedby={addDisabledReason ? addReasonId : undefined}
                onClick={addMember}
              >
                Add {itemWord}
              </Button>
              {addDisabledReason ? (
                <span id={addReasonId} className="crt-member-limit-reason crt-voice-reads">
                  {addDisabledReason}
                </span>
              ) : (
                <span className="crt-ordered-count crt-voice-counts">
                  {currentOrder.length} / {maxCount}
                </span>
              )}
            </div>
          )}
          {showRemove && removeDisabledReason && !sharedRemoveWithAdd && (
            <span id={removeReasonId} className="crt-member-limit-reason crt-voice-reads">
              {removeDisabledReason}
            </span>
          )}
          {showReorder && reorderDisabledReason && reorderDescribedBy === reorderReasonId && (
            <span id={reorderReasonId} className="crt-member-limit-reason crt-voice-reads">
              {reorderDisabledReason}
            </span>
          )}
          {orderDirty && canMutate && (
            <div className="crt-member-order-undo">
              <span className="crt-value-pending crt-voice-names" data-source={source}>
                Order changed
              </span>
              <Button
                type="button"
                variant="secondary"
                size="sm"
                disabled={locked}
                aria-label={`Undo ${members.label.toLowerCase()} order`}
                onClick={undoOrder}
              >
                Undo
              </Button>
            </div>
          )}
        </div>
      )}
      {orderNotes.map(({ field, text, offer }) => (
        <output key={`${field}:${text}`} className="crt-value-note">
          {text}{" "}
          {offer && onChange && (
            <button type="button" disabled={locked} onClick={() => onChange(field, offer.value)}>
              {offer.label}
            </button>
          )}
        </output>
      ))}
      {orderError && (
        <p className="crt-bitset-error crt-voice-reads" role="alert">
          {orderError}
        </p>
      )}
      <div className="crt-sr-only" aria-live="polite" aria-atomic="true">
        {announcement}
      </div>
    </fieldset>
  );
}
