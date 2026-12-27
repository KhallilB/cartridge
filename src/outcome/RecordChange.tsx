import { type CSSProperties, type ReactNode, useRef, useState } from "react";
import { type FieldValue, fieldValuesEqual, recordLabel } from "../inspector/model";
import type { DerivedValue, EntitySchema, FieldAvailability, RecordRef } from "../ipc/types";
import { useMakeRoom } from "../ui/useMakeRoom";
import type { PartLinks } from "./Part";
import { Result } from "./Result";
import { ValueRows, type ValueRowsProps } from "./ValueRows";
import { factsOf, withoutFacts } from "./facts";
import {
  type Outcome,
  type PreviewRecord,
  type Shared,
  isOnlyChoice,
  memberName,
  withTitles,
} from "./model";
import { readShown, useTellShown } from "./shownRecords";
import { type Highlight, useHighlight } from "./useHighlight";
import { useSlow } from "./useSlow";

export interface RecordChangeProps
  extends Pick<
    ValueRowsProps,
    | "values"
    | "names"
    | "pictures"
    | "errors"
    | "source"
    | "only"
    | "locked"
    | "onClearField"
    | "onRawError"
    | "epoch"
  > {
  readonly schema: EntitySchema;
  readonly preview: PreviewRecord;
  /** Why the change can't be shown, when previewing itself failed. */
  readonly failed: string | null;
  /** True while `preview` still answers an earlier change, or none yet. */
  readonly updating?: boolean;
  /** True when `locked` only lasts until a save or refresh finishes. */
  readonly waiting?: boolean;
  readonly saved: boolean;
  /** True when the game has a newer version than the one shown as it was. */
  readonly outdated?: boolean;
  /** The version these values were last saved as from here, once it is on screen. */
  readonly savedAt?: number;
  readonly onChange?: (field: string, value: FieldValue) => void;
  /** A number box holds text that isn't a value yet, or null once none does. */
  readonly onHalfTyped?: (field: string | null) => void;
  /** For an owner that shows the values somewhere else too. */
  readonly highlight?: Highlight;
  /** Opens a linked record while stashing the caller's unsaved edits. */
  readonly onJump?: (target: RecordRef, label?: string) => void;
  readonly linkableSchemas?: ReadonlySet<string>;
  /** What to show under the number of others who change too. */
  readonly others?: (shared: Shared) => ReactNode;
}

/** More than this get a smaller picture above them. */
const MANY_MEMBERS = 3;
/** What slides when a member joins, or a reason appears under a value. */
const ROWS = ".crt-value-row:not(.crt-value-details *), .crt-value-heading, .crt-value-details";
const NO_AVAILABILITY: Readonly<Record<string, FieldAvailability>> = {};
const NO_DERIVED: readonly DerivedValue[] = [];

/** The result on top, and the values that make it underneath. */
export function RecordChange(p: RecordChangeProps) {
  const { schema, preview, failed, locked, only, updating = false, waiting = false } = p;
  const { before, after } = preview;
  const error = failed === null ? preview.error : null;
  const own = useHighlight();
  const highlight = p.highlight ?? own;
  const slow = useSlow(updating, JSON.stringify(p.values));
  const [opening, setOpening] = useState<{ readonly field: string } | null>(null);

  const typing = useTellShown(p, p.onHalfTyped);
  const { base, values, editable, errors, unplaced } = readShown(p);
  const changed = editable.some(({ name }) => !fieldValuesEqual(base[name], values[name]));

  const recordName = recordLabel(schema, before.record);
  const nameMember = (member: number) =>
    memberName(schema.fields.find((f) => f.display?.member === member)?.display?.group, member);
  const titled = (outcome?: Outcome | null) =>
    outcome ? withTitles(outcome, recordName, nameMember) : null;
  const now = titled(before.outcome);
  const next = failed === null ? titled(after?.outcome) : null;
  const split = changed && (after !== null || failed !== null);
  const orderField = schema.members?.order_field ?? null;
  const orderMatchesPreview =
    orderField === null ||
    fieldValuesEqual(preview.edits[orderField] ?? base[orderField], values[orderField]);
  const memberOrderApplied = Boolean(
    split && failed === null && error === null && next !== null && orderMatchesPreview,
  );
  const memberAfterReady = Boolean(
    split && failed === null && error === null && after !== null && orderMatchesPreview,
  );
  const namedAs = ((memberOrderApplied ? next : null) ?? now)?.members ?? [];

  const links: PartLinks = {
    highlight,
    paused: locked,
    onOpen: (field) => setOpening({ field }),
    labelOf: (name) => {
      const field = editable.find((f) => f.name === name);
      const fixed = isOnlyChoice(before.limits[name], base[name], values[name]);
      return field && !fixed ? field.label : null;
    },
  };
  // What holds for the record is said once, as it will be when that can be shown.
  const live = split && failed === null && after ? after : before;
  // Who else changes is known without an outcome. A problem is only mended by one that lacks it.
  const problem = (live.outcome ?? before.outcome)?.link_problem;
  const said = [problem, live.shared?.text].filter((text) => text !== undefined);
  const members = Math.max(now?.members.length ?? 0, next?.members.length ?? 0);
  const pieces = p.pictures ? [now, next] : [];
  const pictured = pieces.some((o) => o?.members.some((member) => member.picture));
  // Only what is saved sets these, so that no change but a first place moves the values below.
  const details = now?.main.details.length ?? 0;
  const asFacts = { main: details > 1, members: !pictured };
  const facts = now ? factsOf(now, split ? next : null, asFacts) : [];
  const savedFacts = now ? factsOf(now, null, asFacts) : [];
  // Without any saved ones the first to appear make their own room, as their values do.
  const lines = savedFacts.length > 0 ? savedFacts : facts;
  // The order of a team matters. Anything else needs a number only to be told apart.
  const isNumbered = (title: string) =>
    pictured || namedAs.filter((member) => member.title.text === title).length > 1;
  const [editedAt, setEditedAt] = useState(p.savedAt);
  if (changed && editedAt !== p.savedAt) setEditedAt(p.savedAt);
  const root = useRef<HTMLDivElement>(null);
  useMakeRoom(root, ROWS);

  return (
    <div
      ref={root}
      {...typing}
      className="crt-record-change"
      data-result={now ? true : undefined}
      data-many={(pictured && members > MANY_MEMBERS) || undefined}
      data-tall={(pictured && members >= MANY_MEMBERS) || undefined}
      data-pictured={pictured || undefined}
      data-portrait={pieces.some((o) => o?.main.picture) || undefined}
      data-fresh={(!changed && editedAt !== p.savedAt) || undefined}
      data-details={details}
      data-place={now?.place || (split && next?.place) ? true : undefined}
      data-facts={lines.length > 0 || undefined}
      style={
        {
          "--crt-result-members": pictured ? members : 0,
          "--crt-facts": lines.length,
          "--crt-facts-with-more": lines.filter(({ more }) => more?.length).length,
        } as CSSProperties
      }
    >
      {(now || unplaced || said.length > 0) && (
        <div className="crt-result-block">
          {now && (
            <Result
              now={withoutFacts(now, asFacts)}
              after={next && withoutFacts(next, asFacts)}
              facts={facts}
              failed={failed}
              split={split}
              past={p.saved || (p.outdated ?? false)}
              pictures={p.pictures}
              state={p.source === "agent" && !p.saved ? "proposed" : "committed"}
              outOfDate={error !== null && next !== null}
              updating={updating}
              slow={slow}
              savedAt={p.savedAt}
              links={locked && !waiting ? undefined : links}
            />
          )}
          {said.length > 0 && (
            <div className="crt-result-said">
              {said.map((text, i) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: the problem, then the shared list.
                <p key={i}>{text}</p>
              ))}
              {live.shared && p.others?.(live.shared)}
            </div>
          )}
          {unplaced && (
            <p className="crt-result-reason" role="alert">
              {unplaced}
            </p>
          )}
        </div>
      )}
      <ValueRows
        schema={schema}
        base={base}
        values={values}
        limits={before.limits}
        memberCapabilities={before.member_capabilities}
        availability={live.availability ?? NO_AVAILABILITY}
        beforeAvailability={before.availability ?? NO_AVAILABILITY}
        derived={live.derived ?? NO_DERIVED}
        beforeDerived={before.derived ?? NO_DERIVED}
        afterDerived={split && failed === null && after ? (after.derived ?? NO_DERIVED) : null}
        names={p.names}
        named={after ? [before, after] : [before]}
        pictures={p.pictures}
        memberTitles={namedAs.map(({ title: { text } }, i) =>
          isNumbered(text) && text !== nameMember(i) ? `${i + 1}. ${text}` : text,
        )}
        memberPieces={namedAs}
        memberOrderApplied={memberOrderApplied}
        memberAfterReady={memberAfterReady}
        notes={preview.notes}
        errors={errors}
        source={p.source}
        only={only}
        locked={locked}
        waiting={waiting}
        saved={p.saved}
        highlight={highlight}
        opening={opening}
        onFocusField={(field) => setOpening({ field })}
        onJump={p.onJump}
        linkableSchemas={p.linkableSchemas}
        onChange={p.onChange}
        onClearField={p.onClearField}
        onRawError={p.onRawError}
        epoch={p.epoch}
      />
    </div>
  );
}
