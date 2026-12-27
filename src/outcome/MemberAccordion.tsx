import { type ReactNode, useId, useState } from "react";
import { type FieldValue, fieldValuesEqual } from "../inspector/model";
import type { DerivedValue, FieldAvailability, FieldDescriptor, MemberSchema } from "../ipc/types";
import { Sprite } from "./Sprite";
import type { ValueSource } from "./ValueRow";
import { type OutcomePicture, type OutcomePiece, memberName, partInWords } from "./model";
import { type PictureSource, usePictures } from "./usePictures";

export interface MemberSlotGroup {
  readonly slot: number;
  readonly fixed: readonly string[];
  readonly fields: readonly FieldDescriptor[];
}

export interface MemberAccordionProps {
  readonly members: MemberSchema;
  readonly slots: readonly MemberSlotGroup[];
  readonly memberTitles: readonly string[];
  readonly memberPieces?: readonly OutcomePiece[];
  readonly pictures?: PictureSource;
  readonly base: Readonly<Record<string, FieldValue>>;
  readonly values: Readonly<Record<string, FieldValue>>;
  readonly errors?: Readonly<Record<string, string>>;
  readonly source: ValueSource;
  readonly opening?: { readonly field: string } | null;
  readonly renderRow: (field: FieldDescriptor) => ReactNode;
  readonly renderDerived?: (slot: number) => ReactNode;
}

const NO_ERRORS: Readonly<Record<string, string>> = {};

/** True only when a declared member has >2 fields, multiple sub-groups, lists, or extra states. */
export function shouldUseMemberAccordion(
  members: MemberSchema | null | undefined,
  slots: readonly MemberSlotGroup[],
  availability: Readonly<Record<string, FieldAvailability>>,
  derived: readonly DerivedValue[],
): boolean {
  if (!members || slots.length === 0) return false;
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

/** One-at-a-time member editor with 1-line summaries and profile-ordered sub-groups. */
export function MemberAccordion(p: MemberAccordionProps) {
  const {
    members,
    slots,
    memberTitles,
    memberPieces,
    pictures,
    base,
    values,
    errors = NO_ERRORS,
    source,
    opening,
  } = p;
  const id = useId();
  const [openSlot, setOpenSlot] = useState<number | null>(() => slots[0]?.slot ?? null);
  const [lastOpening, setLastOpening] = useState(opening ?? null);

  if ((opening ?? null) !== lastOpening) {
    setLastOpening(opening ?? null);
    if (opening) {
      const match = slots.find(({ fields }) => fields.some((f) => f.name === opening.field));
      if (match) setOpenSlot(match.slot);
    }
  }

  const activeSlot = openSlot !== null && slots.some((s) => s.slot === openSlot) ? openSlot : null;
  const declaredGroups = members.groups ?? [];

  return (
    <fieldset className="crt-member-accordion" aria-label={members.label}>
      {slots.map(({ slot, fixed, fields }) => {
        const isOpen = activeSlot === slot;
        const triggerId = `${id}-trigger-${slot}`;
        const panelId = `${id}-panel-${slot}`;
        const piece = memberPieces?.[slot];
        const rawTitle = memberTitles[slot] ?? memberName(members.item_label, slot);
        const prefix = `${slot + 1}. `;
        const title =
          memberTitles[slot] !== undefined && !rawTitle.startsWith(prefix)
            ? `${prefix}${rawTitle}`
            : rawTitle;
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
        const subGroups = isOpen ? orderMemberGroups(fields, declaredGroups) : [];

        return (
          <div
            key={slot}
            className="crt-member-item"
            data-member={slot}
            data-open={isOpen || undefined}
            data-invalid={hasError || undefined}
          >
            <button
              id={triggerId}
              type="button"
              className="crt-member-trigger"
              aria-expanded={isOpen}
              aria-controls={panelId}
              onClick={() => setOpenSlot(isOpen ? null : slot)}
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
                {dirty && (
                  <span className="crt-member-mark crt-voice-names" data-source={source}>
                    {source === "agent" ? "Suggested" : "Edited"}
                  </span>
                )}
                <span className="crt-member-chevron" aria-hidden="true">
                  {isOpen ? "▾" : "▸"}
                </span>
              </span>
            </button>
            <section
              id={panelId}
              aria-labelledby={triggerId}
              className="crt-member-panel"
              hidden={!isOpen}
            >
              {isOpen && (
                <>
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
                  {p.renderDerived?.(slot)}
                </>
              )}
            </section>
          </div>
        );
      })}
    </fieldset>
  );
}
