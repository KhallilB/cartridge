import { type CSSProperties, type ReactNode, useRef, useState } from "react";
import { type FieldValue, fieldValuesEqual, recordLabel } from "../inspector/model";
import type { EntitySchema } from "../ipc/types";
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
  isStillThere,
  memberName,
  withTitles,
} from "./model";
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
  readonly onChange: (field: string, value: FieldValue) => void;
  /** For an owner that shows the values somewhere else too. */
  readonly highlight?: Highlight;
  /** What to show under the number of others who change too. */
  readonly others?: (shared: Shared) => ReactNode;
}

/** More than this get a smaller picture above them. */
const MANY_MEMBERS = 3;
/** What slides when a member joins, or a reason appears under a value. */
const ROWS = ".crt-value-row:not(.crt-value-details *), .crt-value-heading, .crt-value-details";

/** The runtime starts a reason with the value's name, which its row already shows. */
function withoutLabel(reason: string, label: string): string {
  const start = `${label}: `;
  if (!reason.startsWith(start)) return reason;
  const rest = reason.slice(start.length);
  return rest.charAt(0).toUpperCase() + rest.slice(1);
}

/** The result on top, and the values that make it underneath. */
export function RecordChange(p: RecordChangeProps) {
  const { schema, preview, failed, locked, only, updating = false, waiting = false } = p;
  const { before, after } = preview;
  const error = failed === null ? preview.error : null;
  const own = useHighlight();
  const highlight = p.highlight ?? own;
  const slow = useSlow(updating, JSON.stringify(p.values));
  const [opening, setOpening] = useState<{ readonly field: string } | null>(null);

  const base = before.record.fields;
  const latest = (after ?? before).record.fields;
  // A member that is removed takes its values with it.
  const values = Object.fromEntries(
    Object.entries(p.values).filter(([name]) => failed !== null || isStillThere(preview, name)),
  );
  const editable = schema.fields.filter(
    ({ name, constraints }) =>
      !constraints.readonly && Object.hasOwn(values, name) && (only?.has(name) ?? true),
  );
  const changed = editable.some(({ name }) => !fieldValuesEqual(base[name], values[name]));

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
      ? { [refusedField.name]: withoutLabel(error, refusedField.label), ...p.errors }
      : p.errors;
  // A value that already shows its own error explains this one too.
  const unplaced = refusedField || Object.keys(p.errors).length > 0 ? null : error;

  const recordName = recordLabel(schema, before.record);
  const nameMember = (member: number) =>
    memberName(schema.fields.find((f) => f.display?.member === member)?.display?.group, member);
  const titled = (outcome?: Outcome | null) =>
    outcome ? withTitles(outcome, recordName, nameMember) : null;
  const now = titled(before.outcome);
  const next = failed === null ? titled(after?.outcome) : null;
  const namedAs = ((changed ? next : null) ?? now)?.members ?? [];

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
  const split = changed && (after !== null || failed !== null);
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
        names={p.names}
        named={after ? [before, after] : [before]}
        pictures={p.pictures}
        memberTitles={namedAs.map(({ title: { text } }, i) =>
          isNumbered(text) && text !== nameMember(i) ? `${i + 1}. ${text}` : text,
        )}
        notes={preview.notes}
        errors={errors}
        source={p.source}
        only={only}
        locked={locked}
        saved={p.saved}
        highlight={highlight}
        opening={opening}
        onChange={p.onChange}
        onRawError={p.onRawError}
        epoch={p.epoch}
      />
    </div>
  );
}
