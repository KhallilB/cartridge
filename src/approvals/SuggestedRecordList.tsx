import { Button } from "@kb.ui/react";
import { useId, useState } from "react";
import { RecordChange } from "../outcome/RecordChange";
import { type SuggestedPerson, inWords } from "./people";
import type { SuggestedRecord, SuggestedRecords } from "./useSuggestedRecords";

/** More people than this start folded, so a long suggestion stays short. */
const SHOWN_AT_FIRST = 3;

export interface SuggestedRecordListProps {
  readonly suggestion: SuggestedRecords;
  /** The same records, by whom they are about. */
  readonly people: readonly SuggestedPerson[];
  readonly locked: boolean;
  /** True when `locked` only lasts until a save finishes. */
  readonly waiting: boolean;
  readonly saved: boolean;
  /** As in `RecordChangeProps`. */
  readonly outdated: boolean;
  readonly onOpenRecord?: (record: SuggestedRecord) => void;
}

/** Each record of a suggestion before and after. Several get their names above them. */
export function SuggestedRecordList(p: SuggestedRecordListProps) {
  const { suggestion, people, saved, onOpenRecord } = p;
  const { records, names, failed, updating, edited } = suggestion;
  const id = useId();
  const [showAll, setShowAll] = useState(false);
  const [everShown, setEverShown] = useState(false);
  const several = records.length > 1;
  const more = people.slice(SHOWN_AT_FIRST);
  const isShown = (i: number) => showAll || i < SHOWN_AT_FIRST;
  const listed = people.flatMap((person, i) => {
    const hidden = !isShown(i);
    // Folding them again only hides them, so half-typed text isn't lost.
    return hidden && !everShown ? [] : person.records.map((record) => ({ record, hidden }));
  });
  return (
    <>
      {listed.map(({ record, hidden }) => {
        const { key, label, schema, preview, listed } = record;
        if (!schema) return null;
        return (
          <div
            key={key}
            className="crt-suggested-record"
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
