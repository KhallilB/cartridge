import { Button } from "@kb.ui/react";
import { type ReactNode, useId, useState } from "react";
import { RecordChange } from "../outcome/RecordChange";
import { type SuggestedPerson, inWords } from "./people";
import type { SuggestedRecord, SuggestedRecords } from "./useSuggestedRecords";

/** More people than this start folded, so a long suggestion stays short. */
const SHOWN_AT_FIRST = 3;

export interface SuggestedRecordListProps {
  readonly suggestion: SuggestedRecords;
  /** The same records, by whom they are about. */
  readonly people: readonly SuggestedPerson[];
  /** Shows only this one, where something else leads to the others. */
  readonly only?: SuggestedPerson | undefined;
  readonly locked: boolean;
  /** True when `locked` only lasts until a save finishes. */
  readonly waiting: boolean;
  readonly saved: boolean;
  /** As in `RecordChangeProps`. */
  readonly outdated: boolean;
  readonly onOpenRecord?: (record: SuggestedRecord) => void;
  /** What goes above them, for those that aren't folded away. */
  readonly above?: ((shown: readonly SuggestedPerson[]) => ReactNode) | undefined;
}

/** Each record of a suggestion before and after. Several get their names above them. */
export function SuggestedRecordList(p: SuggestedRecordListProps) {
  const { suggestion, people, only, saved, onOpenRecord } = p;
  const { records, names, failed, updating, edited } = suggestion;
  const id = useId();
  const [showAll, setShowAll] = useState(false);
  const [everShown, setEverShown] = useState(false);
  /** Who was shown alone so far. */
  const [seen, setSeen] = useState<ReadonlySet<string>>(new Set());
  if (only && !seen.has(only.key)) setSeen(new Set([...seen, only.key]));
  const several = records.length > 1;
  const more = only ? [] : people.slice(SHOWN_AT_FIRST);
  const isShown = ({ key }: SuggestedPerson, i: number) =>
    only ? key === only.key : showAll || i < SHOWN_AT_FIRST;
  const listed = people.flatMap((person, i) => {
    const hidden = !isShown(person, i);
    // Folding them again only hides them, so half-typed text isn't lost.
    const isKept = only ? seen.has(person.key) : everShown;
    return hidden && !isKept
      ? []
      : person.records.map((record) => ({ record, hidden, person: person.key }));
  });
  return (
    <>
      {p.above?.(people.filter(isShown))}
      {listed.map(({ record, hidden, person }) => {
        const { key, label, schema, preview, listed } = record;
        if (!schema) return null;
        return (
          <div
            key={key}
            className="crt-suggested-record"
            data-person={person}
            role={several ? "group" : undefined}
            aria-labelledby={several ? `${id}-${key}` : undefined}
            hidden={hidden}
          >
            {several && (
              <div className="crt-inspector-bar">
                <h5 id={`${id}-${key}`} className="crt-proposal-title crt-voice-names">
                  {label}
                </h5>
                {onOpenRecord && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    aria-label={`Open record ${label}`}
                    onClick={() => onOpenRecord(record)}
                  >
                    Open record
                  </Button>
                )}
              </div>
            )}
            <RecordChange
              schema={schema}
              preview={preview}
              failed={failed ?? (saved ? preview.error : null)}
              updating={updating}
              values={record.values}
              names={names}
              pictures={suggestion.pictures}
              errors={record.errors}
              source="agent"
              only={listed}
              locked={p.locked || listed.size === 0}
              waiting={p.waiting}
              saved={saved}
              outdated={p.outdated}
              onChange={(field, value) => suggestion.onChange(record, field, value)}
              onClearField={(field) => suggestion.onClearField(record, field)}
              onRawError={(field, error) => suggestion.onRawError(record, field, error)}
              onHalfTyped={(field) => suggestion.onHalfTyped(record, field)}
            />
            {record.readOnlyChanges.map(({ label, before, after }) => (
              <p key={label} className="crt-proposal-summary">
                {edited
                  ? `${label} stays ${before}. It can't be saved with your edits.`
                  : `Also ${saved ? "changed" : "changes"} ${label} from ${before} to ${after}.`}
              </p>
            ))}
          </div>
        );
      })}
      {more.length > 0 && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-expanded={showAll}
          onClick={() => {
            setShowAll(!showAll);
            setEverShown(true);
          }}
        >
          {showAll
            ? `Show fewer ${people.some(({ place }) => place) ? "people" : "records"}`
            : `Show ${inWords(more).replace(" ", " more ")}`}
        </Button>
      )}
    </>
  );
}
